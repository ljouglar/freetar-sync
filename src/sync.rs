//! Algorithme de synchronisation bidirectionnelle des favoris.
//!
//! # Stratégie de fusion (merge)
//!
//! La synchronisation utilise une approche **set-based union** :
//! - Chaque favori est identifié de manière unique par son `tab_url`
//! - La fusion = union des deux ensembles (PC ∪ Android)
//! - Pas de notion de "dernière modification" (le localStorage de freetar.de n'en a pas)
//! - Pas de suppression automatique : un favori présent d'un côté est ajouté de l'autre
//!
//! Cette stratégie est conservatrice : on ne perd jamais de données.
//!
//! # Gestion des conflits
//!
//! Il n'y a pas de "conflit" au sens classique, car :
//! - La clé (`tab_url`) est immuable
//! - Les métadonnées (nom, rating) sont données par le site, pas par l'utilisateur
//! - Si un favori existe des deux côtés avec des métadonnées différentes,
//!   on garde la version la plus récente (ou celle du PC par défaut)
//!
//! # Flux
//!
//! ```text
//! ┌─────────┐     pull      ┌──────────┐
//! │ Android │ ──────────→  │ Temp dir │
//! └─────────┘              └──────────┘
//!                                │
//!                          load & parse
//!                                ↓
//! ┌─────────┐              ┌──────────┐
//! │ PC local│ ←──merge───→ │ Android  │
//! └─────────┘              │ favorites│
//!       │                  └──────────┘
//!       ↓ save
//! ┌─────────┐     push      ┌──────────┐
//! │ Merged  │ ──────────→  │ Android  │
//! └─────────┘              └──────────┘
//! ```

use crate::device::{AdbClient, AdbExecutor};
use crate::error::SyncError;
use crate::models::{Favorite, FavoritesCollection, SyncDirection, SyncReport};
use crate::storage::Storage;
use std::path::Path;
use tracing::{debug, info, warn};

/// Fusionne deux collections de favoris (union ensembliste).
///
/// Retourne la collection fusionnée et la liste des favoris ajoutés.
///
/// # Stratégie
/// - Tous les favoris de `base` sont conservés
/// - Les favoris de `other` absents de `base` sont ajoutés
/// - Si un favori existe dans les deux, la version `base` est conservée
///   (l'utilisateur peut choisir `base` = PC ou Android selon la direction)
pub fn merge(
    base: &FavoritesCollection,
    other: &FavoritesCollection,
) -> (FavoritesCollection, Vec<Favorite>) {
    let mut merged = base.clone();
    let mut added = Vec::new();

    for (url, fav) in other.iter() {
        if !merged.contains(url) {
            debug!("+ Nouveau favori : {}", fav);
            merged.insert(fav.clone());
            added.push(fav.clone());
        }
    }

    info!(
        "Fusion : {} (base) + {} (other) = {} (merged), {} ajouté(s)",
        base.len(),
        other.len(),
        merged.len(),
        added.len()
    );

    (merged, added)
}

/// Calcule la différence entre deux collections.
/// Retourne les favoris présents dans `a` mais absents de `b`.
pub fn diff(a: &FavoritesCollection, b: &FavoritesCollection) -> Vec<Favorite> {
    a.iter()
        .filter(|(url, _)| !b.contains(url))
        .map(|(_, fav)| fav.clone())
        .collect()
}

/// Calcule les statistiques de synchronisation sans effectuer la fusion.
pub fn preview(
    local: &FavoritesCollection,
    remote: &FavoritesCollection,
) -> SyncPreview {
    let only_local = diff(local, remote);
    let only_remote = diff(remote, local);
    let common: usize = local
        .iter()
        .filter(|(url, _)| remote.contains(url))
        .count();

    SyncPreview {
        local_count: local.len(),
        remote_count: remote.len(),
        common,
        only_local: only_local.len(),
        only_remote: only_remote.len(),
        merged_total: local.len() + only_remote.len(),
        details_only_local: only_local,
        details_only_remote: only_remote,
    }
}

/// Aperçu d'une synchronisation avant exécution.
#[derive(Debug)]
pub struct SyncPreview {
    /// Nombre de favoris côté PC
    pub local_count: usize,
    /// Nombre de favoris côté Android
    pub remote_count: usize,
    /// Nombre de favoris en commun
    pub common: usize,
    /// Nombre de favoris uniquement sur PC
    pub only_local: usize,
    /// Nombre de favoris uniquement sur Android
    pub only_remote: usize,
    /// Nombre total après fusion
    pub merged_total: usize,
    /// Détail des favoris uniquement sur PC
    pub details_only_local: Vec<Favorite>,
    /// Détail des favoris uniquement sur Android
    pub details_only_remote: Vec<Favorite>,
}

impl std::fmt::Display for SyncPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "╔══════════════════════════════════╗")?;
        writeln!(f, "║     Aperçu de synchronisation    ║")?;
        writeln!(f, "╠══════════════════════════════════╣")?;
        writeln!(f, "║ PC (local)      : {:>5} favoris  ║", self.local_count)?;
        writeln!(f, "║ Android (remote): {:>5} favoris  ║", self.remote_count)?;
        writeln!(f, "║ En commun       : {:>5}          ║", self.common)?;
        writeln!(f, "║ Seulement PC    : {:>5}          ║", self.only_local)?;
        writeln!(f, "║ Seulement Android:{:>5}          ║", self.only_remote)?;
        writeln!(f, "║ Total après sync: {:>5}          ║", self.merged_total)?;
        writeln!(f, "╚══════════════════════════════════╝")?;

        if !self.details_only_local.is_empty() {
            writeln!(f, "\n📱 → PC uniquement :")?;
            for fav in &self.details_only_local {
                writeln!(f, "  • {}", fav)?;
            }
        }

        if !self.details_only_remote.is_empty() {
            writeln!(f, "\n🖥  → Android uniquement :")?;
            for fav in &self.details_only_remote {
                writeln!(f, "  • {}", fav)?;
            }
        }

        Ok(())
    }
}

/// Orchestrateur de synchronisation de haut niveau.
///
/// Coordonne les opérations entre ADB, Storage et l'algorithme de merge.
pub struct SyncEngine<E: AdbExecutor> {
    adb: AdbClient<E>,
    storage: Storage,
}

impl<E: AdbExecutor> SyncEngine<E> {
    /// Crée un nouveau moteur de synchronisation.
    pub fn new(adb: AdbClient<E>, storage: Storage) -> Self {
        Self { adb, storage }
    }

    /// Pull : récupère les favoris Android et les fusionne avec les favoris locaux.
    ///
    /// 1. Pull du fichier depuis Android
    /// 2. Charge les favoris locaux (PC)
    /// 3. Fusionne (local = base, android = ajouts)
    /// 4. Sauvegarde le résultat localement
    pub fn pull(&self, temp_dir: &Path) -> std::result::Result<SyncReport, SyncError> {
        info!("=== PULL : Android → PC ===");

        // 1. Pull depuis Android
        let temp_file = temp_dir.join("android_favorites.json");
        self.adb
            .pull_favorites(&temp_file)
            .map_err(SyncError::Adb)?;

        // 2. Charge les deux collections
        let android = Storage::load_from_file(&temp_file).map_err(SyncError::Storage)?;
        let local = self.storage.load_local().map_err(SyncError::Storage)?;

        if android.is_empty() {
            warn!("Aucun favori trouvé sur Android");
        }

        // 3. Backup avant modification
        self.storage
            .create_backup(&local)
            .map_err(SyncError::Storage)?;

        // 4. Fusion : local est la base, on ajoute les favoris Android
        let (merged, added) = merge(&local, &android);
        let unchanged = local.len();
        let total = merged.len();

        // 5. Sauvegarde locale
        self.storage
            .save_local(&merged)
            .map_err(SyncError::Storage)?;

        let report = SyncReport {
            added,
            unchanged,
            total,
            direction: SyncDirection::Pull,
        };

        info!("{}", report.summary());
        Ok(report)
    }

    /// Push : envoie les favoris PC vers Android.
    ///
    /// 1. Charge les favoris locaux (PC)
    /// 2. Écrit dans un fichier temporaire
    /// 3. Push vers Android
    pub fn push(&self, temp_dir: &Path) -> std::result::Result<SyncReport, SyncError> {
        info!("=== PUSH : PC → Android ===");

        // 1. Charge les favoris locaux
        let local = self.storage.load_local().map_err(SyncError::Storage)?;

        if local.is_empty() {
            return Err(SyncError::NoFavorites {
                side: "PC".to_string(),
            });
        }

        // 2. Écrit dans un fichier temporaire
        let temp_file = temp_dir.join("freetar-favorites.json");
        Storage::save_to_file(&temp_file, &local).map_err(SyncError::Storage)?;

        // 3. Push vers Android
        self.adb
            .push_favorites(&temp_file)
            .map_err(SyncError::Adb)?;

        let total = local.len();
        let report = SyncReport {
            added: Vec::new(),
            unchanged: total,
            total,
            direction: SyncDirection::Push,
        };

        info!("{}", report.summary());
        Ok(report)
    }

    /// Sync bidirectionnelle : fusionne les deux côtés et met à jour les deux.
    ///
    /// 1. Pull depuis Android
    /// 2. Charge les favoris locaux
    /// 3. Fusionne les deux
    /// 4. Sauvegarde localement
    /// 5. Push vers Android
    pub fn sync(&self, temp_dir: &Path) -> std::result::Result<SyncReport, SyncError> {
        info!("=== SYNC BIDIRECTIONNELLE : PC ↔ Android ===");

        // 1. Pull depuis Android
        let temp_file = temp_dir.join("android_favorites.json");
        self.adb
            .pull_favorites(&temp_file)
            .map_err(SyncError::Adb)?;

        // 2. Charge les deux collections
        let android = Storage::load_from_file(&temp_file).map_err(SyncError::Storage)?;
        let local = self.storage.load_local().map_err(SyncError::Storage)?;

        // 3. Backup avant modification
        self.storage
            .create_backup(&local)
            .map_err(SyncError::Storage)?;

        // 4. Fusion bidirectionnelle (union)
        let (merged, added_from_android) = merge(&local, &android);
        let added_from_local = diff(&merged, &android);
        let total = merged.len();

        // 5. Sauvegarde locale
        self.storage
            .save_local(&merged)
            .map_err(SyncError::Storage)?;

        // 6. Push vers Android
        let push_file = temp_dir.join("freetar-favorites.json");
        Storage::save_to_file(&push_file, &merged).map_err(SyncError::Storage)?;
        self.adb
            .push_favorites(&push_file)
            .map_err(SyncError::Adb)?;

        let mut all_added = added_from_android;
        all_added.extend(added_from_local);

        let unchanged = total - all_added.len();
        let report = SyncReport {
            added: all_added,
            unchanged,
            total,
            direction: SyncDirection::Bidirectional,
        };

        info!("{}", report.summary());
        Ok(report)
    }

    /// Aperçu de la synchronisation sans modification.
    pub fn preview(&self, temp_dir: &Path) -> std::result::Result<SyncPreview, SyncError> {
        info!("=== APERÇU : comparaison PC ↔ Android ===");

        let temp_file = temp_dir.join("android_favorites.json");
        self.adb
            .pull_favorites(&temp_file)
            .map_err(SyncError::Adb)?;

        let android = Storage::load_from_file(&temp_file).map_err(SyncError::Storage)?;
        let local = self.storage.load_local().map_err(SyncError::Storage)?;

        Ok(preview(&local, &android))
    }

    /// Accès au storage sous-jacent.
    pub fn storage(&self) -> &Storage {
        &self.storage
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Favorite;

    fn fav(url: &str, artist: &str, song: &str) -> Favorite {
        Favorite {
            artist_name: artist.to_string(),
            song: song.to_string(),
            tab_type: "Chords".to_string(),
            rating: "4.0".to_string(),
            tab_url: url.to_string(),
        }
    }

    fn collection_with(favs: Vec<Favorite>) -> FavoritesCollection {
        let mut col = FavoritesCollection::new();
        for f in favs {
            col.insert(f);
        }
        col
    }

    #[test]
    fn test_merge_disjoint() {
        let a = collection_with(vec![
            fav("/a", "Artist A", "Song A"),
        ]);
        let b = collection_with(vec![
            fav("/b", "Artist B", "Song B"),
        ]);

        let (merged, added) = merge(&a, &b);
        assert_eq!(merged.len(), 2);
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].tab_url, "/b");
    }

    #[test]
    fn test_merge_overlap() {
        let a = collection_with(vec![
            fav("/a", "Artist A", "Song A"),
            fav("/common", "Common", "Song"),
        ]);
        let b = collection_with(vec![
            fav("/b", "Artist B", "Song B"),
            fav("/common", "Common", "Song"),
        ]);

        let (merged, added) = merge(&a, &b);
        assert_eq!(merged.len(), 3); // /a, /common, /b
        assert_eq!(added.len(), 1); // Only /b was added
    }

    #[test]
    fn test_merge_identical() {
        let a = collection_with(vec![
            fav("/a", "Artist", "Song"),
            fav("/b", "Artist", "Song2"),
        ]);
        let b = a.clone();

        let (merged, added) = merge(&a, &b);
        assert_eq!(merged.len(), 2);
        assert_eq!(added.len(), 0);
    }

    #[test]
    fn test_merge_empty_base() {
        let a = FavoritesCollection::new();
        let b = collection_with(vec![
            fav("/x", "X", "X"),
            fav("/y", "Y", "Y"),
        ]);

        let (merged, added) = merge(&a, &b);
        assert_eq!(merged.len(), 2);
        assert_eq!(added.len(), 2);
    }

    #[test]
    fn test_merge_empty_other() {
        let a = collection_with(vec![
            fav("/x", "X", "X"),
        ]);
        let b = FavoritesCollection::new();

        let (merged, added) = merge(&a, &b);
        assert_eq!(merged.len(), 1);
        assert_eq!(added.len(), 0);
    }

    #[test]
    fn test_merge_both_empty() {
        let a = FavoritesCollection::new();
        let b = FavoritesCollection::new();

        let (merged, added) = merge(&a, &b);
        assert_eq!(merged.len(), 0);
        assert_eq!(added.len(), 0);
    }

    #[test]
    fn test_diff() {
        let a = collection_with(vec![
            fav("/a", "A", "A"),
            fav("/common", "C", "C"),
        ]);
        let b = collection_with(vec![
            fav("/b", "B", "B"),
            fav("/common", "C", "C"),
        ]);

        let diff_a_b = diff(&a, &b);
        assert_eq!(diff_a_b.len(), 1);
        assert_eq!(diff_a_b[0].tab_url, "/a");

        let diff_b_a = diff(&b, &a);
        assert_eq!(diff_b_a.len(), 1);
        assert_eq!(diff_b_a[0].tab_url, "/b");
    }

    #[test]
    fn test_preview() {
        let local = collection_with(vec![
            fav("/local", "Local", "Only"),
            fav("/common1", "Common", "1"),
            fav("/common2", "Common", "2"),
        ]);
        let remote = collection_with(vec![
            fav("/remote", "Remote", "Only"),
            fav("/common1", "Common", "1"),
            fav("/common2", "Common", "2"),
        ]);

        let p = preview(&local, &remote);
        assert_eq!(p.local_count, 3);
        assert_eq!(p.remote_count, 3);
        assert_eq!(p.common, 2);
        assert_eq!(p.only_local, 1);
        assert_eq!(p.only_remote, 1);
        assert_eq!(p.merged_total, 4);
    }

    #[test]
    fn test_merge_preserves_base_metadata() {
        // Si un favori existe des deux côtés avec des métadonnées différentes,
        // la version de base (premier argument) est conservée.
        let a = collection_with(vec![Favorite {
            artist_name: "Base Artist".to_string(),
            song: "Base Song".to_string(),
            tab_type: "Chords".to_string(),
            rating: "5.0".to_string(),
            tab_url: "/shared".to_string(),
        }]);
        let b = collection_with(vec![Favorite {
            artist_name: "Other Artist".to_string(),
            song: "Other Song".to_string(),
            tab_type: "Tab".to_string(),
            rating: "3.0".to_string(),
            tab_url: "/shared".to_string(),
        }]);

        let (merged, added) = merge(&a, &b);
        assert_eq!(added.len(), 0);
        let fav = merged.get("/shared").unwrap();
        assert_eq!(fav.artist_name, "Base Artist"); // Base préservée
        assert_eq!(fav.rating, "5.0");
    }

    #[test]
    fn test_merge_large_collections() {
        // Test de performance basique avec beaucoup de favoris
        let mut a = FavoritesCollection::new();
        let mut b = FavoritesCollection::new();

        for i in 0..1000 {
            a.insert(fav(
                &format!("/a/{}", i),
                &format!("Artist {}", i),
                &format!("Song {}", i),
            ));
        }
        for i in 500..1500 {
            b.insert(fav(
                &format!("/a/{}", i),
                &format!("Artist {}", i),
                &format!("Song {}", i),
            ));
        }

        let (merged, added) = merge(&a, &b);
        assert_eq!(merged.len(), 1500); // 0..1499
        assert_eq!(added.len(), 500); // 1000..1499 from b
    }

    #[test]
    fn test_merge_is_commutative_in_size() {
        let a = collection_with(vec![
            fav("/a", "A", "A"),
            fav("/common", "C", "C"),
        ]);
        let b = collection_with(vec![
            fav("/b", "B", "B"),
            fav("/common", "C", "C"),
        ]);

        let (merged_ab, _) = merge(&a, &b);
        let (merged_ba, _) = merge(&b, &a);

        // L'union est commutative en taille
        assert_eq!(merged_ab.len(), merged_ba.len());
    }
}
