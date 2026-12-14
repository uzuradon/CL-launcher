use futures_util::stream::{self, StreamExt};
use serde::Serialize;
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tauri::{AppHandle, Emitter, Manager};

static TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

#[derive(Serialize, Clone)]
struct Progress {
    instance_id: String,
    stage: String,
    current: usize,
    total: usize,
}

pub struct Task {
    pub url: String,
    pub dest: PathBuf,
    pub size: Option<u64>,
    pub sha1: Option<String>,
}

pub fn report(app: &AppHandle, instance_id: &str, stage: &str, current: usize, total: usize) {
    let _ = app.emit(
        "launch-progress",
        Progress {
            instance_id: instance_id.to_string(),
            stage: stage.to_string(),
            current,
            total,
        },
    );
}

pub fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .user_agent("CLLauncher/0.2 (personal launcher)")
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())
}

pub fn root_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("minecraft");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let res = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("{}: {}", url, e))?;
    if !res.status().is_success() {
        return Err(format!("{} -> HTTP {}", url, res.status()));
    }
    res.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| format!("{}: {}", url, e))
}

pub async fn fetch_json(client: &reqwest::Client, url: &str) -> Result<Value, String> {
    let bytes = fetch_bytes(client, url).await?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

pub async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let bytes = fetch_bytes(client, url).await?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

pub async fn download(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    size: Option<u64>,
    sha1: Option<&str>,
) -> Result<(), String> {
    if let Ok(meta) = fs::metadata(dest) {
        if meta.len() > 0 && size.map_or(true, |s| s == meta.len()) {
            return Ok(());
        }
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut last_err = String::new();
    for _ in 0..3 {
        match fetch_bytes(client, url).await {
            Ok(bytes) => {
                if let Some(expected) = sha1 {
                    if hex::encode(Sha1::digest(&bytes)) != expected {
                        last_err = format!("ハッシュが一致しません: {}", url);
                        continue;
                    }
                }
                let n = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
                let mut tmp_name = dest.file_name().unwrap_or_default().to_os_string();
                tmp_name.push(format!(".{}.part", n));
                let tmp = dest.with_file_name(tmp_name);
                tokio::fs::write(&tmp, &bytes).await.map_err(|e| e.to_string())?;
                tokio::fs::rename(&tmp, dest).await.map_err(|e| e.to_string())?;
                return Ok(());
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

pub async fn run_downloads(
    app: &AppHandle,
    client: &reqwest::Client,
    instance_id: &str,
    stage: &str,
    tasks: Vec<Task>,
) -> Result<(), String> {
    let total = tasks.len();
    report(app, instance_id, stage, 0, total);
    if total == 0 {
        return Ok(());
    }
    let done = Arc::new(AtomicUsize::new(0));
    let results: Vec<Result<(), String>> = stream::iter(tasks)
        .map(|t| {
            let client = client.clone();
            let app = app.clone();
            let done = done.clone();
            let stage = stage.to_string();
            let instance_id = instance_id.to_string();
            async move {
                let r = download(&client, &t.url, &t.dest, t.size, t.sha1.as_deref()).await;
                let n = done.fetch_add(1, Ordering::SeqCst) + 1;
                if n % 8 == 0 || n == total {
                    report(&app, &instance_id, &stage, n, total);
                }
                r
            }
        })
        .buffer_unordered(24)
        .collect()
        .await;
    for r in results {
        r?;
    }
    Ok(())
}

pub fn task_from(art: &Value, dest: PathBuf) -> Option<Task> {
    let url = art["url"].as_str().filter(|u| !u.is_empty())?.to_string();
    Some(Task {
        url,
        dest,
        size: art["size"].as_u64(),
        sha1: art["sha1"].as_str().map(String::from),
    })
}
