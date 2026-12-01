use std::fs;
use std::path::PathBuf;
use rand::Rng;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub port: u16,
    pub data_dir: PathBuf,
    pub bios_dir: PathBuf,
    pub default_roms_dir: PathBuf,
    pub static_dir: PathBuf,
    pub jwt_secret: String,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let port = std::env::var("PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(4567);

        let data_dir = PathBuf::from(
            std::env::var("DATA_DIR").unwrap_or_else(|_| "/data".to_string()),
        );
        let bios_dir = std::env::var("BIOS_DIR")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("bios"));
        let default_roms_dir = PathBuf::from(
            std::env::var("ROMS_DIR").unwrap_or_else(|_| "/roms".to_string()),
        );
        let static_dir = PathBuf::from(
            std::env::var("STATIC_DIR").unwrap_or_else(|_| "/app/static".to_string()),
        );

        let _ = fs::create_dir_all(&data_dir);
        let _ = fs::create_dir_all(&bios_dir);
        let _ = fs::create_dir_all(data_dir.join("media"));
        let _ = fs::create_dir_all(data_dir.join("staging"));

        let jwt_secret = std::env::var("JWT_SECRET").unwrap_or_else(|_| {
            let secret_path = data_dir.join("jwt.secret");
            if let Ok(existing) = fs::read_to_string(&secret_path) {
                let trimmed = existing.trim().to_string();
                if trimmed.len() >= 32 {
                    return trimmed;
                }
            }
            let bytes: [u8; 32] = rand::thread_rng().gen();
            let generated = hex::encode(bytes);
            let _ = fs::write(&secret_path, &generated);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o600));
            }
            generated
        });

        Self {
            port,
            data_dir,
            bios_dir,
            default_roms_dir,
            static_dir,
            jwt_secret,
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("romvault.db")
    }

    pub fn bios_dir(&self) -> PathBuf {
        self.bios_dir.clone()
    }

    pub fn media_dir(&self) -> PathBuf {
        self.data_dir.join("media")
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.data_dir.join("staging")
    }
}
