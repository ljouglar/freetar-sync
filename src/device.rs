//! Interaction avec Android Debug Bridge (ADB).
//!
//! Ce module encapsule toutes les opérations ADB nécessaires :
//! - Détection d'appareils connectés
//! - Transfert de fichiers (pull/push)
//! - Exécution de commandes shell sur l'appareil
//!
//! # Stratégie d'accès aux favoris
//!
//! Les favoris freetar.de sont dans le `localStorage` du navigateur.
//! Sur Android, le localStorage de Chrome est stocké dans :
//! `/data/data/com.android.chrome/app_chrome/Default/Local Storage/`
//!
//! **Ce répertoire est inaccessible sans root.**
//!
//! Notre approche utilise donc le fichier d'export JSON de freetar.de :
//! 1. L'utilisateur exporte ses favoris via l'interface web → fichier JSON
//! 2. On récupère ce fichier via ADB depuis le stockage accessible
//! 3. On fusionne localement
//! 4. On push le fichier fusionné vers Android
//! 5. L'utilisateur importe via l'interface web
//!
//! Chemin par défaut du fichier exporté : `/sdcard/Download/freetar-favorites.json`

use crate::error::AdbError;
use crate::models::{DeviceInfo, DeviceState};
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::{debug, info};

/// Chemin par défaut du fichier de favoris sur Android.
pub const DEFAULT_ANDROID_PATH: &str = "/sdcard/Download/freetar-favorites.json";

/// Nom de l'exécutable ADB.
const ADB_BINARY: &str = "adb";

/// Trait pour abstraire les appels ADB (permet le mocking dans les tests).
pub trait AdbExecutor: Send + Sync {
    /// Exécute une commande ADB et retourne (stdout, stderr).
    fn execute(&self, args: &[&str]) -> std::result::Result<(String, String), AdbError>;
}

/// Implémentation réelle qui exécute ADB via subprocess.
#[derive(Debug, Default, Clone)]
pub struct RealAdbExecutor;

impl AdbExecutor for RealAdbExecutor {
    fn execute(&self, args: &[&str]) -> std::result::Result<(String, String), AdbError> {
        debug!("Exécution ADB : {} {}", ADB_BINARY, args.join(" "));

        let output = Command::new(ADB_BINARY)
            .args(args)
            .output()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    AdbError::NotFound
                } else {
                    AdbError::Io(e)
                }
            })?;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        debug!("ADB stdout: {}", stdout.trim());
        if !stderr.is_empty() {
            debug!("ADB stderr: {}", stderr.trim());
        }

        if !output.status.success() {
            // Vérifie les erreurs connues
            if stderr.contains("no devices") || stderr.contains("device not found") {
                return Err(AdbError::NoDevice);
            }
            if stderr.contains("more than one device") {
                return Err(AdbError::MultipleDevices);
            }
            return Err(AdbError::CommandFailed {
                command: format!("{} {}", ADB_BINARY, args.join(" ")),
                stderr,
            });
        }

        Ok((stdout, stderr))
    }
}

/// Client ADB principal, paramétré par l'exécuteur pour la testabilité.
pub struct AdbClient<E: AdbExecutor = RealAdbExecutor> {
    executor: E,
    /// Serial de l'appareil cible (si plusieurs connectés).
    serial: Option<String>,
    /// Chemin du fichier de favoris sur Android.
    android_path: String,
}

impl AdbClient<RealAdbExecutor> {
    /// Crée un client ADB avec l'exécuteur réel.
    pub fn new() -> Self {
        Self {
            executor: RealAdbExecutor,
            serial: None,
            android_path: DEFAULT_ANDROID_PATH.to_string(),
        }
    }
}

impl<E: AdbExecutor> AdbClient<E> {
    /// Crée un client avec un exécuteur personnalisé (pour les tests).
    pub fn with_executor(executor: E) -> Self {
        Self {
            executor,
            serial: None,
            android_path: DEFAULT_ANDROID_PATH.to_string(),
        }
    }

    /// Définit le serial de l'appareil cible.
    pub fn with_serial(mut self, serial: String) -> Self {
        self.serial = Some(serial);
        self
    }

    /// Définit le chemin du fichier de favoris sur Android.
    pub fn with_android_path(mut self, path: String) -> Self {
        self.android_path = path;
        self
    }

    /// Retourne le chemin Android configuré.
    pub fn android_path(&self) -> &str {
        &self.android_path
    }

    /// Construit les arguments ADB avec le serial si spécifié.
    fn build_args<'a>(&'a self, args: &[&'a str]) -> Vec<&'a str> {
        let mut full_args = Vec::new();
        if let Some(ref serial) = self.serial {
            full_args.push("-s");
            full_args.push(serial.as_str());
        }
        full_args.extend_from_slice(args);
        full_args
    }

    /// Exécute une commande ADB.
    fn run(&self, args: &[&str]) -> std::result::Result<String, AdbError> {
        let full_args = self.build_args(args);
        let (stdout, _) = self.executor.execute(&full_args)?;
        Ok(stdout)
    }

    /// Vérifie que ADB est installé et accessible.
    pub fn check_adb(&self) -> std::result::Result<String, AdbError> {
        let (stdout, _) = self.executor.execute(&["version"])?;
        let version = stdout.lines().next().unwrap_or("unknown").to_string();
        info!("ADB détecté : {}", version);
        Ok(version)
    }

    /// Liste les appareils Android connectés.
    pub fn list_devices(&self) -> std::result::Result<Vec<DeviceInfo>, AdbError> {
        let (stdout, _) = self.executor.execute(&["devices", "-l"])?;
        let devices = parse_devices_output(&stdout);

        info!("{} appareil(s) détecté(s)", devices.len());
        for device in &devices {
            debug!("  → {}", device);
        }

        Ok(devices)
    }

    /// Détecte et valide un appareil unique connecté.
    /// Retourne une erreur si aucun ou plusieurs appareils sans serial spécifié.
    pub fn detect_device(&self) -> std::result::Result<DeviceInfo, AdbError> {
        let devices = self.list_devices()?;

        if devices.is_empty() {
            return Err(AdbError::NoDevice);
        }

        // Si un serial est spécifié, chercher cet appareil
        if let Some(ref serial) = self.serial {
            return devices
                .into_iter()
                .find(|d| &d.serial == serial)
                .ok_or_else(|| AdbError::NoDevice);
        }

        // Filtrer les appareils autorisés
        let authorized: Vec<_> = devices
            .into_iter()
            .filter(|d| d.state == DeviceState::Device)
            .collect();

        match authorized.len() {
            0 => Err(AdbError::Unauthorized),
            1 => Ok(authorized.into_iter().next().unwrap()),
            _ => Err(AdbError::MultipleDevices),
        }
    }

    /// Copie un fichier depuis l'appareil Android vers le PC.
    pub fn pull_file(
        &self,
        remote_path: &str,
        local_path: &Path,
    ) -> std::result::Result<PathBuf, AdbError> {
        let local_str = local_path.to_string_lossy();
        info!("Pull : {} → {}", remote_path, local_str);

        let output = self.run(&["pull", remote_path, &local_str])?;

        // Vérifie que le fichier a bien été transféré
        if output.contains("does not exist") || output.contains("No such file") {
            return Err(AdbError::FileNotFound {
                path: remote_path.to_string(),
            });
        }

        if !local_path.exists() {
            return Err(AdbError::FileNotFound {
                path: remote_path.to_string(),
            });
        }

        info!("Fichier récupéré : {}", local_str);
        Ok(local_path.to_path_buf())
    }

    /// Copie un fichier depuis le PC vers l'appareil Android.
    pub fn push_file(
        &self,
        local_path: &Path,
        remote_path: &str,
    ) -> std::result::Result<(), AdbError> {
        let local_str = local_path.to_string_lossy();
        info!("Push : {} → {}", local_str, remote_path);

        if !local_path.exists() {
            return Err(AdbError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Fichier local introuvable : {}", local_str),
            )));
        }

        let output = self.run(&["push", &local_str, remote_path])?;

        if output.contains("error") || output.contains("failed") {
            return Err(AdbError::CommandFailed {
                command: format!("push {} {}", local_str, remote_path),
                stderr: output,
            });
        }

        info!("Fichier envoyé : {}", remote_path);
        Ok(())
    }

    /// Vérifie si un fichier existe sur l'appareil.
    pub fn file_exists(&self, remote_path: &str) -> std::result::Result<bool, AdbError> {
        let result = self.run(&["shell", "ls", remote_path]);
        match result {
            Ok(output) => Ok(!output.contains("No such file")),
            Err(AdbError::CommandFailed { stderr, .. }) => {
                if stderr.contains("No such file") {
                    Ok(false)
                } else {
                    Err(AdbError::CommandFailed {
                        command: format!("shell ls {}", remote_path),
                        stderr,
                    })
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Récupère les favoris depuis l'appareil Android.
    /// Pull le fichier exporté et retourne son contenu.
    pub fn pull_favorites(&self, local_dest: &Path) -> std::result::Result<PathBuf, AdbError> {
        self.pull_file(&self.android_path.clone(), local_dest)
    }

    /// Envoie le fichier de favoris vers l'appareil Android.
    pub fn push_favorites(&self, local_src: &Path) -> std::result::Result<(), AdbError> {
        self.push_file(local_src, &self.android_path.clone())
    }
}

/// Parse la sortie de `adb devices -l` pour extraire les informations.
fn parse_devices_output(output: &str) -> Vec<DeviceInfo> {
    output
        .lines()
        .skip(1) // Saute la ligne "List of devices attached"
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 2 {
                return None;
            }

            let serial = parts[0].to_string();
            let state = DeviceState::from(parts[1]);

            // Extraire le modèle depuis "model:XXX"
            let model = parts.iter().find_map(|p| {
                p.strip_prefix("model:").map(|m| m.replace('_', " "))
            });

            Some(DeviceInfo {
                serial,
                model,
                state,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Mock ADB executor pour les tests.
    pub struct MockAdbExecutor {
        responses: Mutex<Vec<std::result::Result<(String, String), AdbError>>>,
    }

    impl MockAdbExecutor {
        pub fn new(
            responses: Vec<std::result::Result<(String, String), AdbError>>,
        ) -> Self {
            Self {
                responses: Mutex::new(responses),
            }
        }
    }

    impl AdbExecutor for MockAdbExecutor {
        fn execute(&self, _args: &[&str]) -> std::result::Result<(String, String), AdbError> {
            let mut responses = self.responses.lock().unwrap();
            if responses.is_empty() {
                panic!("MockAdbExecutor: pas de réponse configurée");
            }
            responses.remove(0)
        }
    }

    #[test]
    fn test_parse_devices_single() {
        let output = "List of devices attached\n\
                      ABCD1234    device usb:1-2 product:flame model:Pixel_4 device:flame transport_id:1\n";

        let devices = parse_devices_output(output);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].serial, "ABCD1234");
        assert_eq!(devices[0].model, Some("Pixel 4".to_string()));
        assert_eq!(devices[0].state, DeviceState::Device);
    }

    #[test]
    fn test_parse_devices_multiple() {
        let output = "List of devices attached\n\
                      ABCD1234    device model:Pixel_4\n\
                      EFGH5678    unauthorized\n";

        let devices = parse_devices_output(output);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[1].state, DeviceState::Unauthorized);
    }

    #[test]
    fn test_parse_devices_empty() {
        let output = "List of devices attached\n\n";
        let devices = parse_devices_output(output);
        assert!(devices.is_empty());
    }

    #[test]
    fn test_detect_no_device() {
        let mock = MockAdbExecutor::new(vec![Ok((
            "List of devices attached\n\n".to_string(),
            String::new(),
        ))]);

        let client = AdbClient::with_executor(mock);
        let result = client.detect_device();
        assert!(matches!(result, Err(AdbError::NoDevice)));
    }

    #[test]
    fn test_detect_single_device() {
        let mock = MockAdbExecutor::new(vec![Ok((
            "List of devices attached\nABCD1234    device model:Pixel_4\n\n".to_string(),
            String::new(),
        ))]);

        let client = AdbClient::with_executor(mock);
        let device = client.detect_device().unwrap();
        assert_eq!(device.serial, "ABCD1234");
    }

    #[test]
    fn test_detect_multiple_devices_error() {
        let mock = MockAdbExecutor::new(vec![Ok((
            "List of devices attached\n\
             ABCD1234    device model:Pixel_4\n\
             EFGH5678    device model:Galaxy_S21\n\n"
                .to_string(),
            String::new(),
        ))]);

        let client = AdbClient::with_executor(mock);
        let result = client.detect_device();
        assert!(matches!(result, Err(AdbError::MultipleDevices)));
    }

    #[test]
    fn test_detect_with_serial() {
        let mock = MockAdbExecutor::new(vec![Ok((
            "List of devices attached\n\
             ABCD1234    device model:Pixel_4\n\
             EFGH5678    device model:Galaxy_S21\n\n"
                .to_string(),
            String::new(),
        ))]);

        let client = AdbClient::with_executor(mock).with_serial("EFGH5678".to_string());
        let device = client.detect_device().unwrap();
        assert_eq!(device.serial, "EFGH5678");
        assert_eq!(device.model, Some("Galaxy S21".to_string()));
    }

    #[test]
    fn test_adb_not_found() {
        let mock = MockAdbExecutor::new(vec![Err(AdbError::NotFound)]);
        let client = AdbClient::with_executor(mock);
        let result = client.check_adb();
        assert!(matches!(result, Err(AdbError::NotFound)));
    }
}
