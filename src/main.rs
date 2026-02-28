//! Point d'entrée de freetar-sync.
//!
//! Dispatch les commandes CLI vers les modules appropriés.

mod cli;
mod device;
mod error;
mod models;
mod storage;
mod sync;

use clap::Parser;
use cli::{BackupAction, Cli, Commands, OutputFormat};
use colored::Colorize;
use device::{AdbClient, RealAdbExecutor};
use storage::Storage;
use sync::SyncEngine;
use tracing::{error, info};

fn main() {
    let cli = Cli::parse();

    // Initialisation du logging
    init_logging(cli.verbose, cli.quiet);

    // Exécution de la commande
    if let Err(e) = run(cli) {
        error!("{}", e);
        eprintln!("{} {}", "Erreur :".red().bold(), e);
        std::process::exit(1);
    }
}

/// Dispatch principal des commandes.
fn run(cli: Cli) -> Result<(), error::FreetarError> {
    match cli.command {
        Commands::Detect => cmd_detect(&cli),
        Commands::Pull { replace } => cmd_pull(&cli, replace),
        Commands::Push => cmd_push(&cli),
        Commands::Sync { dry_run } => cmd_sync(&cli, dry_run),
        Commands::Status => cmd_status(),
        Commands::List { format } => cmd_list(format),
        Commands::Preview => cmd_preview(&cli),
        Commands::Backup { action } => cmd_backup(action),
        Commands::Import { file, replace } => cmd_import(&file, replace),
        Commands::Export { file } => cmd_export(&file),
    }
}

/// Crée un client ADB configuré avec les arguments CLI.
fn make_adb(cli: &Cli) -> AdbClient<RealAdbExecutor> {
    let mut client = AdbClient::new().with_android_path(cli.android_path.clone());
    if let Some(ref serial) = cli.serial {
        client = client.with_serial(serial.clone());
    }
    client
}

/// Crée un moteur de synchronisation.
fn make_engine(
    cli: &Cli,
) -> Result<SyncEngine<RealAdbExecutor>, error::FreetarError> {
    let adb = make_adb(cli);
    let storage = Storage::new()?;
    Ok(SyncEngine::new(adb, storage))
}

// ── Commandes ────────────────────────────────────────────────────────────

/// Détection des appareils Android.
fn cmd_detect(cli: &Cli) -> Result<(), error::FreetarError> {
    let adb = make_adb(cli);

    // Vérifie ADB
    let version = adb.check_adb()?;
    println!("{} {}", "ADB :".green().bold(), version);

    // Liste les appareils
    let devices = adb.list_devices()?;

    if devices.is_empty() {
        println!("{}", "Aucun appareil détecté.".yellow());
        println!("\n{}", "Vérifiez que :".dimmed());
        println!("  {} Le téléphone est connecté en USB", "•".dimmed());
        println!("  {} Le débogage USB est activé", "•".dimmed());
        println!(
            "  {} Le prompt d'autorisation a été accepté sur le téléphone",
            "•".dimmed()
        );
    } else {
        println!(
            "\n{} appareil(s) détecté(s) :\n",
            devices.len().to_string().green().bold()
        );
        for (i, device) in devices.iter().enumerate() {
            let status = match device.state {
                models::DeviceState::Device => "✓".green(),
                models::DeviceState::Unauthorized => "⚠".yellow(),
                _ => "✗".red(),
            };
            println!(
                "  {} {}. {} ({})",
                status,
                i + 1,
                device.serial.bold(),
                device
                    .model
                    .as_deref()
                    .unwrap_or("modèle inconnu")
                    .dimmed()
            );
            println!(
                "     État : {}",
                format!("{}", device.state).dimmed()
            );
        }
    }

    Ok(())
}

/// Pull : récupération des favoris depuis Android.
fn cmd_pull(cli: &Cli, replace: bool) -> Result<(), error::FreetarError> {
    let engine = make_engine(cli)?;
    let temp_dir = tempfile::tempdir().map_err(|e| error::StorageError::Io(e))?;

    // Vérifie l'appareil
    let device = make_adb(cli).detect_device()?;
    println!(
        "{} Appareil : {} ({})",
        "✓".green(),
        device.serial.bold(),
        device.model.as_deref().unwrap_or("inconnu")
    );

    if replace {
        println!("{}", "Mode remplacement : les favoris locaux seront écrasés.".yellow());

        // Pull direct sans merge
        let adb = make_adb(cli);
        let temp_file = temp_dir.path().join("android_favorites.json");
        adb.pull_favorites(&temp_file)?;

        let android = Storage::load_from_file(&temp_file)?;
        let storage = Storage::new()?;

        // Backup avant écrasement
        let local = storage.load_local()?;
        storage.create_backup(&local)?;

        storage.save_local(&android)?;
        println!(
            "{} {} favori(s) importé(s) depuis Android (remplacement)",
            "✓".green(),
            android.len().to_string().bold()
        );
    } else {
        let report = engine.pull(temp_dir.path())?;
        print_sync_report(&report);
    }

    println!(
        "\n{}",
        "N'oubliez pas d'importer le fichier sur Android via freetar.de → Advanced → Import"
            .dimmed()
    );

    Ok(())
}

/// Push : envoi des favoris vers Android.
fn cmd_push(cli: &Cli) -> Result<(), error::FreetarError> {
    let engine = make_engine(cli)?;
    let temp_dir = tempfile::tempdir().map_err(|e| error::StorageError::Io(e))?;

    // Vérifie l'appareil
    let device = make_adb(cli).detect_device()?;
    println!(
        "{} Appareil : {} ({})",
        "✓".green(),
        device.serial.bold(),
        device.model.as_deref().unwrap_or("inconnu")
    );

    let report = engine.push(temp_dir.path())?;
    print_sync_report(&report);

    println!(
        "\n{} Fichier envoyé vers : {}",
        "→".blue(),
        cli.android_path.bold()
    );
    println!(
        "{}",
        "Sur Android : ouvrir freetar.de → Advanced → Import pour charger les favoris."
            .dimmed()
    );

    Ok(())
}

/// Synchronisation bidirectionnelle.
fn cmd_sync(cli: &Cli, dry_run: bool) -> Result<(), error::FreetarError> {
    let engine = make_engine(cli)?;
    let temp_dir = tempfile::tempdir().map_err(|e| error::StorageError::Io(e))?;

    // Vérifie l'appareil
    let device = make_adb(cli).detect_device()?;
    println!(
        "{} Appareil : {} ({})",
        "✓".green(),
        device.serial.bold(),
        device.model.as_deref().unwrap_or("inconnu")
    );

    if dry_run {
        let preview = engine.preview(temp_dir.path())?;
        println!("{}", preview);
        println!("{}", "Mode aperçu — aucune modification effectuée.".yellow());
    } else {
        let report = engine.sync(temp_dir.path())?;
        print_sync_report(&report);

        println!(
            "\n{}",
            "Sur Android : ouvrir freetar.de → Advanced → Import pour charger les favoris fusionnés."
                .dimmed()
        );
    }

    Ok(())
}

/// Affiche l'état des favoris locaux.
fn cmd_status() -> Result<(), error::FreetarError> {
    let storage = Storage::new()?;
    let collection = storage.load_local()?;
    let backups = storage.list_backups()?;

    println!("{}", "État des favoris locaux".bold().underline());
    println!();
    println!(
        "  Favoris    : {}",
        collection.len().to_string().green().bold()
    );
    println!(
        "  Fichier    : {}",
        storage.favorites_path().display().to_string().dimmed()
    );
    println!(
        "  Sauvegardes: {}",
        backups.len().to_string().dimmed()
    );

    if collection.is_empty() {
        println!(
            "\n{}",
            "Aucun favori local. Utilisez 'pull' ou 'import' pour commencer.".yellow()
        );
    }

    Ok(())
}

/// Liste les favoris locaux.
fn cmd_list(format: OutputFormat) -> Result<(), error::FreetarError> {
    let storage = Storage::new()?;
    let collection = storage.load_local()?;

    if collection.is_empty() {
        println!("{}", "Aucun favori local.".yellow());
        return Ok(());
    }

    match format {
        OutputFormat::Json => {
            println!("{}", collection.to_json().map_err(error::StorageError::InvalidJson)?);
        }
        OutputFormat::Simple => {
            for fav in collection.sorted() {
                println!("{}", fav);
            }
        }
        OutputFormat::Table => {
            println!(
                "{:<30} {:<35} {:<10} {:<7}",
                "Artiste".bold(),
                "Chanson".bold(),
                "Type".bold(),
                "Note".bold()
            );
            println!("{}", "─".repeat(82));

            for fav in collection.sorted() {
                println!(
                    "{:<30} {:<35} {:<10} {:<7}",
                    truncate(&fav.artist_name, 28),
                    truncate(&fav.song, 33),
                    fav.tab_type,
                    fav.rating,
                );
            }

            println!("\n{} favori(s)", collection.len().to_string().bold());
        }
    }

    Ok(())
}

/// Aperçu de la synchronisation.
fn cmd_preview(cli: &Cli) -> Result<(), error::FreetarError> {
    let engine = make_engine(cli)?;
    let temp_dir = tempfile::tempdir().map_err(|e| error::StorageError::Io(e))?;

    let preview = engine.preview(temp_dir.path())?;
    println!("{}", preview);

    Ok(())
}

/// Gestion des sauvegardes.
fn cmd_backup(action: BackupAction) -> Result<(), error::FreetarError> {
    let storage = Storage::new()?;

    match action {
        BackupAction::List => {
            let backups = storage.list_backups()?;
            if backups.is_empty() {
                println!("{}", "Aucune sauvegarde.".yellow());
            } else {
                println!("{} sauvegarde(s) :\n", backups.len().to_string().bold());
                for (i, path) in backups.iter().enumerate() {
                    let filename = path.file_name().unwrap_or_default().to_string_lossy();
                    let metadata = std::fs::metadata(path).ok();
                    let size = metadata
                        .map(|m| format!("{:.1} Ko", m.len() as f64 / 1024.0))
                        .unwrap_or_else(|| "?".to_string());

                    println!(
                        "  {}. {} ({})",
                        i + 1,
                        filename.bold(),
                        size.dimmed()
                    );
                }
            }
        }
        BackupAction::Create => {
            let collection = storage.load_local()?;
            match storage.create_backup(&collection)? {
                Some(path) => println!(
                    "{} Sauvegarde créée : {}",
                    "✓".green(),
                    path.display()
                ),
                None => println!("{}", "Aucun favori à sauvegarder.".yellow()),
            }
        }
        BackupAction::Restore { file } => {
            let path = std::path::Path::new(&file);
            let collection = Storage::load_from_file(path)?;

            // Backup actuel avant restauration
            let current = storage.load_local()?;
            storage.create_backup(&current)?;

            storage.save_local(&collection)?;
            println!(
                "{} {} favori(s) restauré(s) depuis {}",
                "✓".green(),
                collection.len().to_string().bold(),
                file.bold()
            );
        }
        BackupAction::Cleanup { keep } => {
            let removed = storage.cleanup_backups(keep)?;
            println!(
                "{} {} sauvegarde(s) supprimée(s), {} conservée(s)",
                "✓".green(),
                removed,
                keep
            );
        }
    }

    Ok(())
}

/// Importe un fichier de favoris.
fn cmd_import(file: &str, replace: bool) -> Result<(), error::FreetarError> {
    let storage = Storage::new()?;
    let path = std::path::Path::new(file);
    let imported = Storage::load_from_file(path)?;

    if imported.is_empty() {
        println!("{}", "Le fichier ne contient aucun favori.".yellow());
        return Ok(());
    }

    if replace {
        let current = storage.load_local()?;
        storage.create_backup(&current)?;
        storage.save_local(&imported)?;
        println!(
            "{} {} favori(s) importé(s) (remplacement)",
            "✓".green(),
            imported.len().to_string().bold()
        );
    } else {
        let current = storage.load_local()?;
        storage.create_backup(&current)?;

        let (merged, added) = sync::merge(&current, &imported);
        storage.save_local(&merged)?;

        println!(
            "{} {} nouveau(x) favori(s) ajouté(s), {} total",
            "✓".green(),
            added.len().to_string().bold(),
            merged.len().to_string().bold()
        );

        if !added.is_empty() {
            println!("\nNouveaux favoris :");
            for fav in &added {
                println!("  {} {}", "+".green(), fav);
            }
        }
    }

    Ok(())
}

/// Exporte les favoris locaux.
fn cmd_export(file: &str) -> Result<(), error::FreetarError> {
    let storage = Storage::new()?;
    let collection = storage.load_local()?;

    if collection.is_empty() {
        println!("{}", "Aucun favori à exporter.".yellow());
        return Ok(());
    }

    let path = std::path::Path::new(file);
    Storage::save_to_file(path, &collection)?;

    println!(
        "{} {} favori(s) exporté(s) vers {}",
        "✓".green(),
        collection.len().to_string().bold(),
        file.bold()
    );

    Ok(())
}

// ── Utilitaires ──────────────────────────────────────────────────────────

/// Affiche un rapport de synchronisation.
fn print_sync_report(report: &models::SyncReport) {
    println!("\n{}", "Résultat de la synchronisation".bold().underline());
    println!("  Direction : {}", report.direction);
    println!(
        "  Ajoutés   : {}",
        report.added.len().to_string().green().bold()
    );
    println!("  Inchangés : {}", report.unchanged);
    println!(
        "  Total     : {}",
        report.total.to_string().bold()
    );

    if !report.added.is_empty() {
        println!("\n  Nouveaux favoris :");
        for fav in &report.added {
            println!("    {} {}", "+".green(), fav);
        }
    }
}

/// Tronque une chaîne à `max_len` caractères.
fn truncate(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}…", &s[..max_len - 1])
    }
}

/// Initialise le système de logging.
fn init_logging(verbose: u8, quiet: bool) {
    if quiet {
        return;
    }

    let level = match verbose {
        0 => "warn",
        1 => "info",
        2 => "debug",
        _ => "trace",
    };

    let filter = format!("freetar_sync={}", level);

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(&filter)),
        )
        .with_target(false)
        .compact()
        .init();

    info!("Logging initialisé (niveau: {})", level);
}
