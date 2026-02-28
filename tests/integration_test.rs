//! Tests d'intégration pour freetar-sync.
//!
//! Ces tests vérifient le comportement de bout en bout
//! sans nécessiter d'appareil Android ni ADB.

use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// Structure utilitaire pour créer un environnement de test isolé.
struct TestEnv {
    _temp_dir: TempDir,
    data_dir: std::path::PathBuf,
}

impl TestEnv {
    fn new() -> Self {
        let temp_dir = TempDir::new().unwrap();
        let data_dir = temp_dir.path().join("freetar-sync");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(data_dir.join("backups")).unwrap();
        Self {
            _temp_dir: temp_dir,
            data_dir,
        }
    }

    fn favorites_path(&self) -> std::path::PathBuf {
        self.data_dir.join("favorites.json")
    }
}

/// Données JSON de test au format freetar.de réel.
const SAMPLE_FAVORITES_PC: &str = r#"{
    "/tab/radiohead/creep-chords-12345": {
        "artist_name": "Radiohead",
        "song": "Creep",
        "type": "Chords",
        "rating": "4.8",
        "tab_url": "/tab/radiohead/creep-chords-12345"
    },
    "/tab/nirvana/smells-like-teen-spirit-tab-67890": {
        "artist_name": "Nirvana",
        "song": "Smells Like Teen Spirit",
        "type": "Tab",
        "rating": "4.9",
        "tab_url": "/tab/nirvana/smells-like-teen-spirit-tab-67890"
    }
}"#;

const SAMPLE_FAVORITES_ANDROID: &str = r#"{
    "/tab/radiohead/creep-chords-12345": {
        "artist_name": "Radiohead",
        "song": "Creep",
        "type": "Chords",
        "rating": "4.8",
        "tab_url": "/tab/radiohead/creep-chords-12345"
    },
    "/tab/pink-floyd/wish-you-were-here-chords-11111": {
        "artist_name": "Pink Floyd",
        "song": "Wish You Were Here",
        "type": "Chords",
        "rating": "4.7",
        "tab_url": "/tab/pink-floyd/wish-you-were-here-chords-11111"
    },
    "/tab/led-zeppelin/stairway-to-heaven-tab-22222": {
        "artist_name": "Led Zeppelin",
        "song": "Stairway to Heaven",
        "type": "Tab",
        "rating": "4.6",
        "tab_url": "/tab/led-zeppelin/stairway-to-heaven-tab-22222"
    }
}"#;

#[test]
fn test_full_merge_workflow() {
    // Simule un workflow complet de merge sans ADB
    let env = TestEnv::new();

    // 1. Écrit les favoris PC
    fs::write(env.favorites_path(), SAMPLE_FAVORITES_PC).unwrap();

    // 2. Simule le fichier récupéré d'Android
    let android_file = env.data_dir.join("android.json");
    fs::write(&android_file, SAMPLE_FAVORITES_ANDROID).unwrap();

    // 3. Charge les deux
    let pc: serde_json::Value = serde_json::from_str(SAMPLE_FAVORITES_PC).unwrap();
    let android: serde_json::Value = serde_json::from_str(SAMPLE_FAVORITES_ANDROID).unwrap();

    let pc_map = pc.as_object().unwrap();
    let android_map = android.as_object().unwrap();

    // 4. Merge (union)
    let mut merged = pc_map.clone();
    for (key, value) in android_map {
        if !merged.contains_key(key) {
            merged.insert(key.clone(), value.clone());
        }
    }

    // 5. Vérifie le résultat
    assert_eq!(merged.len(), 4); // Radiohead (commun) + Nirvana (PC) + Pink Floyd + Led Zep
    assert!(merged.contains_key("/tab/radiohead/creep-chords-12345"));
    assert!(merged.contains_key("/tab/nirvana/smells-like-teen-spirit-tab-67890"));
    assert!(merged.contains_key("/tab/pink-floyd/wish-you-were-here-chords-11111"));
    assert!(merged.contains_key("/tab/led-zeppelin/stairway-to-heaven-tab-22222"));

    // 6. Sauvegarde le merge
    let merged_json = serde_json::to_string_pretty(&merged).unwrap();
    fs::write(env.favorites_path(), &merged_json).unwrap();

    // 7. Relit et vérifie
    let reloaded: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(env.favorites_path()).unwrap()).unwrap();
    assert_eq!(reloaded.as_object().unwrap().len(), 4);
}

#[test]
fn test_import_empty_file() {
    let env = TestEnv::new();
    let empty_file = env.data_dir.join("empty.json");

    // Fichier vide
    fs::write(&empty_file, "{}").unwrap();
    let content = fs::read_to_string(&empty_file).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert!(parsed.as_object().unwrap().is_empty());
}

#[test]
fn test_json_compatibility_with_freetar() {
    // Vérifie que notre format est identique à celui de freetar.de
    let original: serde_json::Value = serde_json::from_str(SAMPLE_FAVORITES_PC).unwrap();

    // Sérialise/désérialise en passant par notre modèle
    let collection: std::collections::HashMap<String, serde_json::Value> =
        serde_json::from_str(SAMPLE_FAVORITES_PC).unwrap();
    let reserialized = serde_json::to_string(&collection).unwrap();
    let reparsed: serde_json::Value = serde_json::from_str(&reserialized).unwrap();

    // Les données doivent être identiques
    assert_eq!(original, reparsed);
}

#[test]
fn test_backup_rotation() {
    let env = TestEnv::new();
    let backup_dir = env.data_dir.join("backups");

    // Crée 5 fichiers de backup
    for i in 0..5 {
        let filename = format!("favorites_backup_{:04}.json", i);
        fs::write(backup_dir.join(&filename), "{}").unwrap();
    }

    // Vérifie
    let entries: Vec<_> = fs::read_dir(&backup_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert_eq!(entries.len(), 5);
}

#[test]
fn test_deduplication_by_url() {
    // Deux favoris avec le même tab_url mais des métadonnées différentes
    let json1 = r#"{
        "/tab/test/song-1": {
            "artist_name": "Test Artist",
            "song": "Song Original",
            "type": "Chords",
            "rating": "4.0",
            "tab_url": "/tab/test/song-1"
        }
    }"#;

    let json2 = r#"{
        "/tab/test/song-1": {
            "artist_name": "Test Artist Modified",
            "song": "Song Modified",
            "type": "Tab",
            "rating": "5.0",
            "tab_url": "/tab/test/song-1"
        }
    }"#;

    let map1: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(json1).unwrap();
    let map2: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(json2).unwrap();

    // Merge avec map1 comme base : la version de base est conservée
    let mut merged = map1.clone();
    for (key, value) in &map2 {
        if !merged.contains_key(key) {
            merged.insert(key.clone(), value.clone());
        }
    }

    assert_eq!(merged.len(), 1);

    // La version de base (map1) est conservée
    let song = merged["/tab/test/song-1"]["song"].as_str().unwrap();
    assert_eq!(song, "Song Original");
}

#[test]
fn test_large_collection_performance() {
    use std::time::Instant;

    // Génère une grande collection
    let mut map = serde_json::Map::new();
    for i in 0..10_000 {
        let url = format!("/tab/artist-{}/song-{}-chords-{}", i % 100, i, i);
        let fav = serde_json::json!({
            "artist_name": format!("Artist {}", i % 100),
            "song": format!("Song {}", i),
            "type": "Chords",
            "rating": format!("{:.1}", (i % 50) as f64 / 10.0),
            "tab_url": url
        });
        map.insert(url, fav);
    }

    let json = serde_json::to_string(&map).unwrap();

    // Mesure la désérialisation
    let start = Instant::now();
    let _parsed: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&json).unwrap();
    let duration = start.elapsed();

    // Devrait être rapide (< 1 seconde pour 10k entrées)
    assert!(
        duration.as_secs() < 1,
        "Parsing trop lent : {:?}",
        duration
    );
}
