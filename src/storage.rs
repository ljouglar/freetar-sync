//! Lecture et écriture des favoris sur le système de fichiers local.
//!
//! Gère :
//! - Le fichier de favoris local du PC (dans le répertoire de données de l'app)
//! - Les fichiers exportés/importés temporaires
//! - La sauvegarde automatique avant modification

use crate::error::StorageError;
use crate::models::FavoritesCollection;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

/// Nom du fichier de favoris local.
const LOCAL_FAVORITES_FILE: &str = "favorites.json";

/// Nom du répertoire de l'application.
const APP_DIR_NAME: &str = "freetar-sync";

/// Nom du dossier de sauvegardes.
const BACKUP_DIR_NAME: &str = "backups";

/// Gestionnaire de stockage des favoris sur le PC.
#[derive(Debug)]
pub struct Storage {
    /// Répertoire de données de l'application.
    data_dir: PathBuf,
}

impl Storage {
    /// Crée un Storage avec le répertoire de données par défaut.
    ///
    /// Utilise `dirs::data_dir()` pour trouver le répertoire approprié :
    /// - Linux : `~/.local/share/freetar-sync/`
    /// - macOS : `~/Library/Application Support/freetar-sync/`
    /// - Windows : `C:\Users\<user>\AppData\Roaming\freetar-sync\`
    pub fn new() -> std::result::Result<Self, StorageError> {
        let base = dirs::data_dir().ok_or(StorageError::DataDirNotFound)?;
        let data_dir = base.join(APP_DIR_NAME);
        Self::with_data_dir(data_dir)
    }

    /// Crée un Storage avec un répertoire personnalisé (pour les tests).
    pub fn with_data_dir(data_dir: PathBuf) -> std::result::Result<Self, StorageError> {
        // Crée les répertoires nécessaires
        fs::create_dir_all(&data_dir)?;
        fs::create_dir_all(data_dir.join(BACKUP_DIR_NAME))?;

        debug!("Storage initialisé dans : {}", data_dir.display());
        Ok(Self { data_dir })
    }

    /// Chemin du fichier de favoris local.
    pub fn favorites_path(&self) -> PathBuf {
        self.data_dir.join(LOCAL_FAVORITES_FILE)
    }

    /// Chemin du répertoire de sauvegardes.
    pub fn backup_dir(&self) -> PathBuf {
        self.data_dir.join(BACKUP_DIR_NAME)
    }

    /// Charge les favoris locaux depuis le fichier JSON.
    /// Retourne une collection vide si le fichier n'existe pas.
    pub fn load_local(&self) -> std::result::Result<FavoritesCollection, StorageError> {
        let path = self.favorites_path();

        if !path.exists() {
            info!("Aucun fichier de favoris local, collection vide créée");
            return Ok(FavoritesCollection::new());
        }

        let content = fs::read_to_string(&path)?;
        let collection = FavoritesCollection::from_json(&content)?;

        info!("{} favori(s) chargé(s) depuis {}", collection.len(), path.display());
        Ok(collection)
    }

    /// Sauvegarde les favoris dans le fichier local.
    pub fn save_local(
        &self,
        collection: &FavoritesCollection,
    ) -> std::result::Result<PathBuf, StorageError> {
        let path = self.favorites_path();
        let json = collection.to_json()?;

        fs::write(&path, &json)?;
        info!(
            "{} favori(s) sauvegardé(s) dans {}",
            collection.len(),
            path.display()
        );

        Ok(path)
    }

    /// Charge des favoris depuis un fichier arbitraire (ex: fichier exporté).
    pub fn load_from_file(path: &Path) -> std::result::Result<FavoritesCollection, StorageError> {
        if !path.exists() {
            return Err(StorageError::FileNotFound {
                path: path.to_string_lossy().to_string(),
            });
        }

        let content = fs::read_to_string(path)?;

        // Gère le cas d'un fichier vide ou "null"
        if content.trim().is_empty() || content.trim() == "null" {
            warn!("Fichier de favoris vide ou null : {}", path.display());
            return Ok(FavoritesCollection::new());
        }

        let collection = FavoritesCollection::from_json(&content)?;
        info!(
            "{} favori(s) chargé(s) depuis {}",
            collection.len(),
            path.display()
        );

        Ok(collection)
    }

    /// Sauvegarde des favoris dans un fichier arbitraire.
    pub fn save_to_file(
        path: &Path,
        collection: &FavoritesCollection,
    ) -> std::result::Result<(), StorageError> {
        let json = collection.to_json()?;

        // Crée le répertoire parent si nécessaire
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        fs::write(path, &json)?;
        info!(
            "{} favori(s) écrits dans {}",
            collection.len(),
            path.display()
        );

        Ok(())
    }

    /// Crée une sauvegarde horodatée des favoris actuels.
    /// Retourne le chemin de la sauvegarde ou None si aucun favori à sauvegarder.
    pub fn create_backup(
        &self,
        collection: &FavoritesCollection,
    ) -> std::result::Result<Option<PathBuf>, StorageError> {
        if collection.is_empty() {
            debug!("Aucun favori à sauvegarder");
            return Ok(None);
        }

        let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let filename = format!("favorites_backup_{}.json", timestamp);
        let backup_path = self.backup_dir().join(filename);

        let json = collection.to_json()?;
        fs::write(&backup_path, &json)?;

        info!("Sauvegarde créée : {}", backup_path.display());
        Ok(Some(backup_path))
    }

    /// Liste les sauvegardes existantes, triées par date (plus récente en premier).
    pub fn list_backups(&self) -> std::result::Result<Vec<PathBuf>, StorageError> {
        let backup_dir = self.backup_dir();

        if !backup_dir.exists() {
            return Ok(Vec::new());
        }

        let mut backups: Vec<PathBuf> = fs::read_dir(&backup_dir)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .map(|ext| ext == "json")
                    .unwrap_or(false)
            })
            .collect();

        // Tri décroissant par nom (les timestamps sont dans le nom)
        backups.sort_by(|a, b| b.cmp(a));

        Ok(backups)
    }

    /// Nettoie les anciennes sauvegardes, ne garde que les `keep` plus récentes.
    pub fn cleanup_backups(&self, keep: usize) -> std::result::Result<usize, StorageError> {
        let backups = self.list_backups()?;
        let mut removed = 0;

        for backup in backups.iter().skip(keep) {
            if fs::remove_file(backup).is_ok() {
                debug!("Sauvegarde supprimée : {}", backup.display());
                removed += 1;
            }
        }

        if removed > 0 {
            info!("{} ancienne(s) sauvegarde(s) supprimée(s)", removed);
        }

        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Favorite;
    use tempfile::TempDir;

    fn temp_storage() -> (Storage, TempDir) {
        let dir = TempDir::new().unwrap();
        let storage = Storage::with_data_dir(dir.path().to_path_buf()).unwrap();
        (storage, dir)
    }

    fn sample_collection() -> FavoritesCollection {
        let mut col = FavoritesCollection::new();
        col.insert(Favorite {
            artist_name: "Radiohead".to_string(),
            song: "Creep".to_string(),
            tab_type: "Chords".to_string(),
            rating: "4.5".to_string(),
            tab_url: "/tab/radiohead/creep-chords-1".to_string(),
        });
        col.insert(Favorite {
            artist_name: "Nirvana".to_string(),
            song: "Smells Like Teen Spirit".to_string(),
            tab_type: "Tab".to_string(),
            rating: "4.8".to_string(),
            tab_url: "/tab/nirvana/smells-like-teen-spirit-tab-1".to_string(),
        });
        col
    }

    #[test]
    fn test_load_empty() {
        let (storage, _dir) = temp_storage();
        let col = storage.load_local().unwrap();
        assert!(col.is_empty());
    }

    #[test]
    fn test_save_and_load() {
        let (storage, _dir) = temp_storage();
        let original = sample_collection();

        storage.save_local(&original).unwrap();
        let loaded = storage.load_local().unwrap();

        assert_eq!(original.len(), loaded.len());
        assert_eq!(
            original.get("/tab/radiohead/creep-chords-1"),
            loaded.get("/tab/radiohead/creep-chords-1")
        );
    }

    #[test]
    fn test_load_from_file_not_found() {
        let result = Storage::load_from_file(Path::new("/nonexistent/file.json"));
        assert!(result.is_err());
    }

    #[test]
    fn test_load_from_file_empty() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("empty.json");
        fs::write(&path, "").unwrap();

        let col = Storage::load_from_file(&path).unwrap();
        assert!(col.is_empty());
    }

    #[test]
    fn test_load_from_file_null() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("null.json");
        fs::write(&path, "null").unwrap();

        let col = Storage::load_from_file(&path).unwrap();
        assert!(col.is_empty());
    }

    #[test]
    fn test_backup_and_list() {
        let (storage, _dir) = temp_storage();
        let col = sample_collection();

        let backup1 = storage.create_backup(&col).unwrap();
        assert!(backup1.is_some());

        // Petit délai pour garantir des timestamps différents
        std::thread::sleep(std::time::Duration::from_millis(1100));

        let backup2 = storage.create_backup(&col).unwrap();
        assert!(backup2.is_some());

        let backups = storage.list_backups().unwrap();
        assert_eq!(backups.len(), 2);

        // Plus récente en premier
        assert!(backups[0] > backups[1]);
    }

    #[test]
    fn test_backup_empty_collection() {
        let (storage, _dir) = temp_storage();
        let col = FavoritesCollection::new();

        let backup = storage.create_backup(&col).unwrap();
        assert!(backup.is_none());
    }

    #[test]
    fn test_cleanup_backups() {
        let (storage, _dir) = temp_storage();
        let col = sample_collection();

        // Crée 3 sauvegardes
        for _ in 0..3 {
            storage.create_backup(&col).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1100));
        }

        let before = storage.list_backups().unwrap();
        assert_eq!(before.len(), 3);

        // Ne garde que 1
        let removed = storage.cleanup_backups(1).unwrap();
        assert_eq!(removed, 2);

        let after = storage.list_backups().unwrap();
        assert_eq!(after.len(), 1);
    }

    #[test]
    fn test_save_to_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("subdir").join("export.json");

        let col = sample_collection();
        Storage::save_to_file(&path, &col).unwrap();

        assert!(path.exists());
        let loaded = Storage::load_from_file(&path).unwrap();
        assert_eq!(col.len(), loaded.len());
    }
}
