//! Test helpers shared by the unit tests of several modules. Compiled for tests only.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A fresh empty directory under the system temp dir, removed on drop. No external crate needed.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hekaton-core-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A config over a fresh directory whose `config.json` holds `json`, with an empty environment.
pub(crate) fn temp_config(json: &str) -> (TempDir, crate::config::Config) {
    temp_config_env(json, &[])
}

/// [`temp_config`] with these environment variables set.
pub(crate) fn temp_config_env(
    json: &str,
    vars: &[(&str, &str)],
) -> (TempDir, crate::config::Config) {
    let dir = TempDir::new("cfg");
    let paths = crate::paths::Paths::in_dir(dir.path());
    std::fs::write(paths.config(), json).expect("write config");
    let mut env = crate::env::MapEnv::new();
    for (k, v) in vars {
        env.set(k, v);
    }
    (dir, crate::config::Config::new(paths, env))
}
