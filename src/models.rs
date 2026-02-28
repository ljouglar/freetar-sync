//! Modèle de données des favoris freetar.de
//!
//! Structure calquée sur le format réel du localStorage de freetar.de :
//! ```json
//! {
//!   "/tab/artist-name/song-name-chords-12345": {
//!     "artist_name": "Artist Name",
//!     "song": "Song Name",
//!     "type": "Chords",
//!     "rating": "4.5",
//!     "tab_url": "/tab/artist-name/song-name-chords-12345"
//!   }
//! }
//! ```

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Représente un favori individuel tel que stocké par freetar.de.
///
/// La clé unique est `tab_url` — c'est l'identifiant naturel
/// utilisé par le site pour indexer les favoris dans localStorage.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Favorite {
    /// Nom de l'artiste (ex: "Radiohead")
    pub artist_name: String,

    /// Nom de la chanson (ex: "Creep")
    pub song: String,

    /// Type de tablature (ex: "Chords", "Tab", "Bass")
    #[serde(rename = "type")]
    pub tab_type: String,

    /// Note moyenne sous forme de chaîne (ex: "4.5")
    pub rating: String,

    /// URL relative de la tablature — sert de clé unique
    /// (ex: "/tab/radiohead/creep-chords-12345")
    pub tab_url: String,
}

impl Favorite {
    /// Calcule un hash SHA-256 du favori pour comparaison de contenu.
    /// Basé sur `tab_url` uniquement car c'est l'identifiant unique.
    pub fn content_hash(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.tab_url.as_bytes());
        format!("{:x}", hasher.finalize())
    }
}

impl std::fmt::Display for Favorite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} - {} [{}] (★ {})",
            self.artist_name, self.song, self.tab_type, self.rating
        )
    }
}

/// Collection complète de favoris, indexée par `tab_url`.
///
/// C'est le format exact de sérialisation/désérialisation
/// compatible avec freetar.de (localStorage key "favorites").
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct FavoritesCollection(pub HashMap<String, Favorite>);

impl FavoritesCollection {
    /// Crée une collection vide.
    pub fn new() -> Self {
        Self(HashMap::new())
    }

    /// Nombre de favoris dans la collection.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Vérifie si la collection est vide.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Ajoute un favori. La clé est `tab_url`.
    pub fn insert(&mut self, fav: Favorite) {
        self.0.insert(fav.tab_url.clone(), fav);
    }

    /// Supprime un favori par son URL.
    pub fn remove(&mut self, tab_url: &str) -> Option<Favorite> {
        self.0.remove(tab_url)
    }

    /// Récupère un favori par son URL.
    pub fn get(&self, tab_url: &str) -> Option<&Favorite> {
        self.0.get(tab_url)
    }

    /// Vérifie si un favori existe.
    pub fn contains(&self, tab_url: &str) -> bool {
        self.0.contains_key(tab_url)
    }

    /// Itère sur tous les favoris.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Favorite)> {
        self.0.iter()
    }

    /// Retourne les URLs de tous les favoris.
    pub fn urls(&self) -> Vec<&String> {
        self.0.keys().collect()
    }

    /// Sérialise en JSON (format compatible freetar.de).
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.0)
    }

    /// Désérialise depuis un JSON (format freetar.de).
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let map: HashMap<String, Favorite> = serde_json::from_str(json)?;
        Ok(Self(map))
    }

    /// Retourne les favoris triés par artiste puis par chanson.
    pub fn sorted(&self) -> Vec<&Favorite> {
        let mut favs: Vec<&Favorite> = self.0.values().collect();
        favs.sort_by(|a, b| {
            a.artist_name
                .to_lowercase()
                .cmp(&b.artist_name.to_lowercase())
                .then_with(|| a.song.to_lowercase().cmp(&b.song.to_lowercase()))
        });
        favs
    }
}

/// Résultat d'une opération de synchronisation.
#[derive(Debug, Clone)]
pub struct SyncReport {
    /// Favoris ajoutés (présents seulement dans la source)
    pub added: Vec<Favorite>,

    /// Favoris déjà présents des deux côtés
    pub unchanged: usize,

    /// Nombre total après fusion
    pub total: usize,

    /// Direction de la synchronisation
    pub direction: SyncDirection,
}

impl SyncReport {
    /// Résumé lisible de l'opération.
    pub fn summary(&self) -> String {
        format!(
            "Sync {} : {} ajouté(s), {} inchangé(s), {} total",
            self.direction,
            self.added.len(),
            self.unchanged,
            self.total
        )
    }
}

/// Direction de synchronisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncDirection {
    /// Android → PC
    Pull,
    /// PC → Android
    Push,
    /// Fusion bidirectionnelle
    Bidirectional,
}

impl std::fmt::Display for SyncDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncDirection::Pull => write!(f, "Android → PC"),
            SyncDirection::Push => write!(f, "PC → Android"),
            SyncDirection::Bidirectional => write!(f, "PC ↔ Android"),
        }
    }
}

/// Informations sur un appareil Android connecté.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    /// Identifiant série de l'appareil
    pub serial: String,
    /// Modèle de l'appareil (si disponible)
    pub model: Option<String>,
    /// État (device, unauthorized, offline)
    pub state: DeviceState,
}

impl std::fmt::Display for DeviceInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let model = self.model.as_deref().unwrap_or("inconnu");
        write!(f, "{} ({}) [{}]", self.serial, model, self.state)
    }
}

/// État d'un appareil ADB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceState {
    /// Appareil connecté et autorisé
    Device,
    /// En attente d'autorisation USB debugging
    Unauthorized,
    /// Appareil hors ligne
    Offline,
    /// État inconnu
    Unknown(String),
}

impl std::fmt::Display for DeviceState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeviceState::Device => write!(f, "connecté"),
            DeviceState::Unauthorized => write!(f, "non autorisé"),
            DeviceState::Offline => write!(f, "hors ligne"),
            DeviceState::Unknown(s) => write!(f, "{}", s),
        }
    }
}

impl From<&str> for DeviceState {
    fn from(s: &str) -> Self {
        match s.trim() {
            "device" => DeviceState::Device,
            "unauthorized" => DeviceState::Unauthorized,
            "offline" => DeviceState::Offline,
            other => DeviceState::Unknown(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_favorite(url: &str, artist: &str, song: &str) -> Favorite {
        Favorite {
            artist_name: artist.to_string(),
            song: song.to_string(),
            tab_type: "Chords".to_string(),
            rating: "4.5".to_string(),
            tab_url: url.to_string(),
        }
    }

    #[test]
    fn test_favorite_display() {
        let fav = sample_favorite("/tab/radiohead/creep-chords-1", "Radiohead", "Creep");
        assert_eq!(
            format!("{}", fav),
            "Radiohead - Creep [Chords] (★ 4.5)"
        );
    }

    #[test]
    fn test_collection_crud() {
        let mut col = FavoritesCollection::new();
        assert!(col.is_empty());

        let fav = sample_favorite("/tab/radiohead/creep-chords-1", "Radiohead", "Creep");
        col.insert(fav.clone());

        assert_eq!(col.len(), 1);
        assert!(col.contains("/tab/radiohead/creep-chords-1"));
        assert_eq!(col.get("/tab/radiohead/creep-chords-1"), Some(&fav));

        col.remove("/tab/radiohead/creep-chords-1");
        assert!(col.is_empty());
    }

    #[test]
    fn test_json_roundtrip() {
        let mut col = FavoritesCollection::new();
        col.insert(sample_favorite("/tab/a/b-1", "Artist A", "Song B"));
        col.insert(sample_favorite("/tab/c/d-2", "Artist C", "Song D"));

        let json = col.to_json().unwrap();
        let restored = FavoritesCollection::from_json(&json).unwrap();

        assert_eq!(col.len(), restored.len());
        assert_eq!(
            col.get("/tab/a/b-1"),
            restored.get("/tab/a/b-1")
        );
    }

    #[test]
    fn test_json_freetar_format() {
        // Simule le format réel de freetar.de
        let json = r#"{
            "/tab/radiohead/creep-chords-12345": {
                "artist_name": "Radiohead",
                "song": "Creep",
                "type": "Chords",
                "rating": "4.8",
                "tab_url": "/tab/radiohead/creep-chords-12345"
            }
        }"#;

        let col = FavoritesCollection::from_json(json).unwrap();
        assert_eq!(col.len(), 1);

        let fav = col.get("/tab/radiohead/creep-chords-12345").unwrap();
        assert_eq!(fav.artist_name, "Radiohead");
        assert_eq!(fav.song, "Creep");
        assert_eq!(fav.tab_type, "Chords");
        assert_eq!(fav.rating, "4.8");
    }

    #[test]
    fn test_sorted() {
        let mut col = FavoritesCollection::new();
        col.insert(sample_favorite("/tab/z/z-1", "Zeppelin", "Zzz"));
        col.insert(sample_favorite("/tab/a/a-1", "Arctic Monkeys", "Aaa"));
        col.insert(sample_favorite("/tab/a/b-1", "Arctic Monkeys", "Bbb"));

        let sorted = col.sorted();
        assert_eq!(sorted[0].artist_name, "Arctic Monkeys");
        assert_eq!(sorted[0].song, "Aaa");
        assert_eq!(sorted[1].artist_name, "Arctic Monkeys");
        assert_eq!(sorted[1].song, "Bbb");
        assert_eq!(sorted[2].artist_name, "Zeppelin");
    }

    #[test]
    fn test_device_state_from_str() {
        assert_eq!(DeviceState::from("device"), DeviceState::Device);
        assert_eq!(DeviceState::from("unauthorized"), DeviceState::Unauthorized);
        assert_eq!(DeviceState::from("offline"), DeviceState::Offline);
        assert_eq!(
            DeviceState::from("recovery"),
            DeviceState::Unknown("recovery".to_string())
        );
    }
}
