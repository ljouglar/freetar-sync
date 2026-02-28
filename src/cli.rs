//! Interface en ligne de commande (CLI) avec `clap`.
//!
//! Commandes disponibles :
//! - `detect`  : Détecte les appareils Android connectés
//! - `pull`    : Récupère les favoris depuis Android
//! - `push`    : Envoie les favoris vers Android
//! - `sync`    : Synchronisation bidirectionnelle
//! - `status`  : Affiche l'état des favoris locaux
//! - `list`    : Liste les favoris locaux
//! - `preview` : Aperçu de la synchronisation sans modification
//! - `backup`  : Gère les sauvegardes
//! - `import`  : Importe un fichier de favoris
//! - `export`  : Exporte les favoris dans un fichier

use clap::{Parser, Subcommand};

/// freetar-sync — Synchronisation des favoris freetar.de via ADB
#[derive(Parser, Debug)]
#[command(
    name = "freetar-sync",
    version,
    about = "Synchronise les favoris freetar.de entre PC et Android via ADB",
    long_about = "Application de synchronisation bidirectionnelle des favoris du site freetar.de\n\
                  entre un PC Linux/macOS/Windows et un téléphone Android connecté en USB (ADB).\n\n\
                  Workflow typique :\n\
                  1. Sur Android : ouvrir freetar.de → Advanced → Export\n\
                  2. Sur PC : freetar-sync pull   (récupère les favoris)\n\
                  3. Sur PC : freetar-sync sync   (fusionne et renvoie)\n\
                  4. Sur Android : freetar.de → Advanced → Import le fichier fusionné"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Serial de l'appareil Android (si plusieurs connectés)
    #[arg(short, long, global = true)]
    pub serial: Option<String>,

    /// Chemin du fichier de favoris sur Android
    #[arg(
        short = 'p',
        long,
        global = true,
        default_value = "/sdcard/Download/freetar-favorites.json"
    )]
    pub android_path: String,

    /// Niveau de verbosité (-v, -vv, -vvv)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    /// Mode silencieux (pas de sortie sauf erreurs)
    #[arg(short, long, global = true)]
    pub quiet: bool,
}

/// Sous-commandes de l'application.
#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Détecte les appareils Android connectés via ADB
    Detect,

    /// Récupère les favoris depuis Android et les fusionne avec les favoris PC
    Pull {
        /// Ne pas fusionner, remplacer les favoris locaux
        #[arg(long)]
        replace: bool,
    },

    /// Envoie les favoris PC vers Android
    Push,

    /// Synchronisation bidirectionnelle (pull + merge + push)
    Sync {
        /// Afficher l'aperçu sans effectuer la synchronisation
        #[arg(long)]
        dry_run: bool,
    },

    /// Affiche l'état des favoris locaux
    Status,

    /// Liste les favoris locaux
    List {
        /// Format de sortie
        #[arg(short, long, default_value = "table")]
        format: OutputFormat,
    },

    /// Aperçu de la synchronisation sans modification
    Preview,

    /// Gère les sauvegardes
    Backup {
        #[command(subcommand)]
        action: BackupAction,
    },

    /// Importe un fichier de favoris JSON (format freetar.de)
    Import {
        /// Chemin du fichier à importer
        file: String,

        /// Fusionner avec les favoris existants (défaut : oui)
        #[arg(long)]
        replace: bool,
    },

    /// Exporte les favoris locaux dans un fichier JSON
    Export {
        /// Chemin de destination (défaut : ./freetar-favorites.json)
        #[arg(default_value = "freetar-favorites.json")]
        file: String,
    },
}

/// Actions de gestion des sauvegardes.
#[derive(Subcommand, Debug)]
pub enum BackupAction {
    /// Liste les sauvegardes disponibles
    List,

    /// Crée une sauvegarde manuelle
    Create,

    /// Restaure une sauvegarde
    Restore {
        /// Chemin du fichier de sauvegarde
        file: String,
    },

    /// Nettoie les anciennes sauvegardes
    Cleanup {
        /// Nombre de sauvegardes à conserver
        #[arg(short, long, default_value = "5")]
        keep: usize,
    },
}

/// Format de sortie pour la commande `list`.
#[derive(Debug, Clone, clap::ValueEnum)]
pub enum OutputFormat {
    /// Tableau aligné
    Table,
    /// JSON brut (format freetar.de)
    Json,
    /// Une ligne par favori
    Simple,
}
