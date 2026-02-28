//! Gestion centralisée des erreurs avec `thiserror`.
//!
//! Chaque module expose ses erreurs spécifiques, agrégées ici
//! dans un type `FreetarError` unifié pour la couche CLI.

use thiserror::Error;

/// Erreurs liées aux opérations ADB.
#[derive(Error, Debug)]
pub enum AdbError {
    #[error("ADB n'est pas installé ou introuvable dans le PATH")]
    NotFound,

    #[error("Aucun appareil Android connecté")]
    NoDevice,

    #[error("Plusieurs appareils connectés — spécifiez le serial avec --serial")]
    MultipleDevices,

    #[error("Appareil non autorisé (acceptez le prompt de débogage USB sur le téléphone)")]
    Unauthorized,

    #[error("Appareil hors ligne")]
    Offline,

    #[error("Échec de la commande ADB : {command}\n{stderr}")]
    CommandFailed { command: String, stderr: String },

    #[error("Fichier introuvable sur l'appareil : {path}")]
    FileNotFound { path: String },

    #[error("Erreur I/O ADB : {0}")]
    Io(#[from] std::io::Error),

    #[error("Timeout ADB : la commande n'a pas répondu dans le délai imparti")]
    Timeout,
}

/// Erreurs liées au stockage des favoris.
#[derive(Error, Debug)]
pub enum StorageError {
    #[error("Fichier de favoris introuvable : {path}")]
    FileNotFound { path: String },

    #[error("Format JSON invalide : {0}")]
    InvalidJson(#[from] serde_json::Error),

    #[error("Erreur I/O : {0}")]
    Io(#[from] std::io::Error),

    #[error("Répertoire de données inaccessible")]
    DataDirNotFound,
}

/// Erreurs liées à la synchronisation.
#[derive(Error, Debug)]
pub enum SyncError {
    #[error("Erreur ADB : {0}")]
    Adb(#[from] AdbError),

    #[error("Erreur stockage : {0}")]
    Storage(#[from] StorageError),

    #[error("Aucun favori trouvé côté {side}")]
    NoFavorites { side: String },

    #[error("Synchronisation annulée par l'utilisateur")]
    Cancelled,
}

/// Type d'erreur principal de l'application.
#[derive(Error, Debug)]
pub enum FreetarError {
    #[error("{0}")]
    Adb(#[from] AdbError),

    #[error("{0}")]
    Storage(#[from] StorageError),

    #[error("{0}")]
    Sync(#[from] SyncError),

    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

/// Alias de résultat pour l'application.
pub type Result<T> = std::result::Result<T, FreetarError>;
