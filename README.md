# freetar-sync

Synchronisation bidirectionnelle des favoris [freetar.de](https://freetar.de) entre un PC et un téléphone Android via ADB (USB debugging).

## Analyse technique

### Stockage des favoris sur freetar.de

Les favoris sont stockés dans le **`localStorage`** du navigateur sous la clé `"favorites"`. Le format est un objet JSON dont les clés sont les URLs des tablatures :

```json
{
  "/tab/radiohead/creep-chords-12345": {
    "artist_name": "Radiohead",
    "song": "Creep",
    "type": "Chords",
    "rating": "4.8",
    "tab_url": "/tab/radiohead/creep-chords-12345"
  }
}
```

**Points clés :**
- **Clé unique** : `tab_url` (URL relative de la tablature)
- **Pas de timestamp** : aucune information de date de modification
- **Export** : via l'interface web → "Advanced" → "Export" → fichier `freetar-favorites.json`
- **Import** : via l'interface web → "Advanced" → Import (remplacement total, pas de merge natif)

### Accès aux données sur Android

| Méthode                             | Faisabilité     | Notes                                           |
| ----------------------------------- | --------------- | ----------------------------------------------- |
| Accès direct au localStorage Chrome | ❌ Requiert root | `/data/data/com.android.chrome/...` est protégé |
| Chrome DevTools Protocol via ADB    | ⚠️ Complexe      | Nécessite Chrome ouvert + flag debug            |
| **Fichier d'export JSON via ADB**   | ✅ **Retenu**    | Simple, fiable, compatible tous navigateurs     |

### Stratégie retenue

1. L'utilisateur exporte ses favoris via `freetar.de → Advanced → Export`
2. `freetar-sync pull` récupère le fichier via ADB depuis `/sdcard/Download/`
3. Fusion locale (union ensembliste, conservatrice)
4. `freetar-sync push` renvoie le fichier fusionné vers Android
5. L'utilisateur importe via `freetar.de → Advanced → Import`

### Algorithme de synchronisation

**Stratégie : Union ensembliste (set-based merge)**

```
merged = local ∪ android
```

- Chaque favori est identifié par `tab_url`
- L'union ajoute les éléments manquants de chaque côté
- Pas de suppression automatique (conservatif)
- En cas de doublon avec métadonnées différentes : la version "base" est conservée

**Pourquoi pas de timestamp ?** Le localStorage de freetar.de ne stocke aucune date. La déduplication se fait uniquement par `tab_url`.

## Prérequis

- [Rust](https://rustup.rs/) ≥ 1.70
- [ADB](https://developer.android.com/tools/adb) installé et dans le PATH
- Téléphone Android avec débogage USB activé

## Installation

```bash
# Depuis les sources
git clone <repo>
cd freetar_sync
cargo install --path .

# Ou build simple
cargo build --release
# Le binaire est dans target/release/freetar-sync
```

## Utilisation

### Workflow typique

```bash
# 1. Sur Android : ouvrir freetar.de → Advanced → Export

# 2. Vérifier la connexion
freetar-sync detect

# 3. Récupérer les favoris Android
freetar-sync pull

# 4. Voir l'état
freetar-sync status
freetar-sync list

# 5. Synchronisation bidirectionnelle
freetar-sync sync

# 6. Sur Android : ouvrir freetar.de → Advanced → Import
#    (sélectionner le fichier freetar-favorites.json dans Download)
```

### Commandes

| Commande                                | Description                              |
| --------------------------------------- | ---------------------------------------- |
| `detect`                                | Détecte les appareils Android connectés  |
| `pull [--replace]`                      | Récupère et fusionne les favoris Android |
| `push`                                  | Envoie les favoris PC vers Android       |
| `sync [--dry-run]`                      | Synchronisation bidirectionnelle         |
| `status`                                | État des favoris locaux                  |
| `list [-f table\|json\|simple]`         | Liste les favoris                        |
| `preview`                               | Aperçu sans modification                 |
| `import <file> [--replace]`             | Importe un fichier JSON                  |
| `export [file]`                         | Exporte en JSON                          |
| `backup list\|create\|restore\|cleanup` | Gestion des sauvegardes                  |

### Options globales

```
-s, --serial <SERIAL>     Sélectionner un appareil spécifique
-p, --android-path <PATH> Chemin du fichier sur Android (défaut: /sdcard/Download/freetar-favorites.json)
-v, -vv, -vvv             Verbosité (info, debug, trace)
-q, --quiet               Mode silencieux
```

## Architecture

```
src/
├── main.rs      → Point d'entrée, dispatch des commandes, affichage
├── cli.rs       → Définition CLI avec clap (derive)
├── models.rs    → Structures de données (Favorite, FavoritesCollection, etc.)
├── error.rs     → Types d'erreurs avec thiserror
├── device.rs    → Wrapper ADB (détection, pull, push) avec trait pour mocking
├── storage.rs   → Lecture/écriture fichiers, sauvegardes
└── sync.rs      → Algorithme de fusion, moteur de synchronisation
tests/
└── integration_test.rs → Tests d'intégration end-to-end
```

### Flux de données

```
┌─────────────┐     ADB pull     ┌──────────┐
│   Android   │ ───────────────→ │ Temp dir │
│  (export)   │                  └─────┬────┘
└─────────────┘                        │ load
                                       ↓
┌─────────────┐                  ┌──────────┐
│  PC local   │ ←───── merge ──→ │ Android  │
│ (storage)   │                  │  (data)  │
└──────┬──────┘                  └──────────┘
       │ save
       ↓
┌─────────────┐     ADB push     ┌──────────┐
│   Merged    │ ───────────────→ │ Android  │
│   (file)    │                  │ (import) │
└─────────────┘                  └──────────┘
```

### Gestion des erreurs

- `thiserror` pour les types d'erreurs typés par module (`AdbError`, `StorageError`, `SyncError`)
- `anyhow` disponible pour les erreurs génériques
- `FreetarError` agrège toutes les erreurs pour la couche CLI
- Codes de sortie : 0 = succès, 1 = erreur

### Testabilité

Le module ADB utilise un trait `AdbExecutor` :
```rust
pub trait AdbExecutor: Send + Sync {
    fn execute(&self, args: &[&str]) -> Result<(String, String), AdbError>;
}
```

Cela permet d'injecter un `MockAdbExecutor` dans les tests sans avoir besoin d'un appareil réel.

## Tests

```bash
# Tous les tests
cargo test

# Tests spécifiques
cargo test models         # Tests du modèle de données
cargo test device         # Tests ADB (mockés)
cargo test storage        # Tests stockage fichiers
cargo test sync           # Tests algorithme de merge
cargo test integration    # Tests d'intégration
```

**40 tests** couvrent :
- Sérialisation/désérialisation JSON (compatibilité freetar.de)
- CRUD sur les collections
- Parsing de la sortie `adb devices`
- Détection d'erreurs ADB (pas d'appareil, multiples appareils, non autorisé)
- Merge : disjoints, overlapping, identiques, vide, large (10k entrées)
- Commutativité de l'union en taille
- Préservation des métadonnées de la base
- Stockage : sauvegarde, restauration, rotation des backups
- Gestion des fichiers vides / null

## Packaging & Distribution

### Build multiplateforme

```bash
# Linux
cargo build --release

# Cross-compilation Windows (depuis Linux)
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu

# macOS (depuis macOS ou avec cross)
cargo build --release --target x86_64-apple-darwin

# Avec cross (Docker-based)
cargo install cross
cross build --release --target aarch64-unknown-linux-gnu
```

Le profil `release` dans `Cargo.toml` active LTO + strip pour des binaires optimisés (~3-4 Mo).

### Évolutions possibles

| Fonctionnalité           | Bibliothèque        | Notes                                           |
| ------------------------ | ------------------- | ----------------------------------------------- |
| GUI native               | `egui` / `eframe`   | UI immédiate, cross-platform                    |
| GUI web (desktop app)    | `tauri`             | WebView + Rust backend                          |
| Auto-update              | `self_update` crate | Téléchargement depuis GitHub Releases           |
| Chrome DevTools Protocol | `chromiumoxide`     | Accès direct au localStorage sans export manuel |
| Notifications système    | `notify-rust`       | Alertes de synchronisation                      |
| Encryption at rest       | `aes-gcm`           | Chiffrement des sauvegardes                     |

## Points ouverts / Risques

| Risque                              | Impact                                      | Mitigation                                               |
| ----------------------------------- | ------------------------------------------- | -------------------------------------------------------- |
| Format freetar.de change            | Parsing cassé                               | Sérialisation flexible via serde, tests de format        |
| localStorage inaccessible sans root | Nécessite export manuel                     | Workflow documenté, possible évolution vers CDP          |
| ADB non installé                    | Commandes échouent                          | Message d'erreur clair avec instructions                 |
| Fichier corrompu                    | Perte de données                            | Backup automatique avant chaque modification             |
| Aucun timestamp dans les favoris    | Impossible de résoudre les "vrais" conflits | Stratégie conservatrice (union), pas de suppression auto |
| Navigateur non-Chrome sur Android   | Chemin d'export différent                   | Path configurable via `--android-path`                   |

## Licence

MIT
