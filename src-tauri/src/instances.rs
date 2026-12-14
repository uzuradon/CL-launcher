use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::AppHandle;

use crate::util::*;

const LOADERS: [&str; 5] = ["vanilla", "fabric", "quilt", "forge", "neoforge"];

fn default_ram() -> u32 {
    4096
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub loader: String,
    #[serde(default)]
    pub loader_version: String,
    #[serde(default = "default_ram")]
    pub ram_mb: u32,
    #[serde(default)]
    pub java_path: String,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub icon: String,
}

#[derive(Serialize)]
pub struct LoaderVersion {
    pub version: String,
    pub stable: bool,
}

pub fn instances_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = root_dir(app)?.join("instances");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn instance_dir(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("不正なインスタンスIDです".to_string());
    }
    Ok(instances_dir(app)?.join(id))
}

pub fn load_instance(app: &AppHandle, id: &str) -> Result<Instance, String> {
    let path = instance_dir(app, id)?.join("instance.json");
    let text = fs::read_to_string(&path).map_err(|_| "インスタンスが見つかりません".to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn save_instance(app: &AppHandle, inst: &Instance) -> Result<(), String> {
    let dir = instance_dir(app, &inst.id)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(inst).map_err(|e| e.to_string())?;
    fs::write(dir.join("instance.json"), text).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_instances(app: AppHandle) -> Result<Vec<Instance>, String> {
    let dir = instances_dir(&app)?;
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let path = entry.path().join("instance.json");
            if let Ok(text) = fs::read_to_string(&path) {
                if let Ok(inst) = serde_json::from_str::<Instance>(&text) {
                    out.push(inst);
                }
            }
        }
    }
    out.sort_by_key(|i| i.created);
    Ok(out)
}

#[tauri::command]
pub fn create_instance(
    app: AppHandle,
    name: String,
    mc_version: String,
    loader: String,
    loader_version: String,
) -> Result<Instance, String> {
    if !LOADERS.contains(&loader.as_str()) {
        return Err("不明なローダーです".to_string());
    }
    if mc_version.trim().is_empty() {
        return Err("Minecraftのバージョンを選んでください".to_string());
    }
    if loader != "vanilla" && loader_version.trim().is_empty() {
        return Err("ローダーのバージョンを選んでください".to_string());
    }
    let name = name.trim().to_string();
    let name = if name.is_empty() {
        format!("{} {}", loader, mc_version)
    } else {
        name
    };
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let slug: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(16)
        .collect::<String>()
        .to_lowercase();
    let slug = if slug.is_empty() { "instance".to_string() } else { slug };
    let inst = Instance {
        id: format!("{}-{}", slug, millis),
        name,
        mc_version: mc_version.trim().to_string(),
        loader,
        loader_version: loader_version.trim().to_string(),
        ram_mb: default_ram(),
        java_path: String::new(),
        created: millis,
        icon: String::new(),
    };
    save_instance(&app, &inst)?;
    Ok(inst)
}

#[tauri::command]
pub fn update_instance(app: AppHandle, instance: Instance) -> Result<Instance, String> {
    let mut current = load_instance(&app, &instance.id)?;
    let name = instance.name.trim();
    if !name.is_empty() {
        current.name = name.to_string();
    }
    current.ram_mb = instance.ram_mb.clamp(512, 65536);
    current.java_path = instance.java_path.trim().to_string();
    if instance.icon.is_empty() {
        current.icon = String::new();
    } else if instance.icon.starts_with("data:image/") && instance.icon.len() < 600_000 {
        current.icon = instance.icon.clone();
    } else {
        return Err("アイコン画像が不正、または大きすぎます".to_string());
    }
    save_instance(&app, &current)?;
    Ok(current)
}

#[tauri::command]
pub fn delete_instance(app: AppHandle, instance_id: String) -> Result<(), String> {
    let dir = instance_dir(&app, &instance_id)?;
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_instance_dir(app: AppHandle, instance_id: String) -> Result<(), String> {
    let dir = instance_dir(&app, &instance_id)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let prog = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(prog)
        .arg(&dir)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn xml_versions(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<version>") {
        let after = &rest[i + 9..];
        match after.find("</version>") {
            Some(j) => {
                out.push(after[..j].trim().to_string());
                rest = &after[j + 10..];
            }
            None => break,
        }
    }
    out
}

fn neoforge_prefix(mc: &str) -> Option<String> {
    let parts: Vec<&str> = mc.split('.').collect();
    if parts.len() < 2 || parts[0] != "1" {
        return None;
    }
    let minor: u32 = parts[1].parse().ok()?;
    let patch: u32 = parts.get(2).and_then(|p| p.parse().ok()).unwrap_or(0);
    Some(format!("{}.{}.", minor, patch))
}

#[tauri::command]
pub async fn get_loader_versions(loader: String, mc_version: String) -> Result<Vec<LoaderVersion>, String> {
    let client = http()?;
    match loader.as_str() {
        "fabric" | "quilt" => {
            let url = if loader == "fabric" {
                format!("https://meta.fabricmc.net/v2/versions/loader/{}", mc_version)
            } else {
                format!("https://meta.quiltmc.org/v3/versions/loader/{}", mc_version)
            };
            let json = fetch_json(&client, &url).await?;
            Ok(json
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    let ver = e["loader"]["version"].as_str()?;
                    let stable = e["loader"]["stable"]
                        .as_bool()
                        .unwrap_or(!(ver.contains("beta") || ver.contains("pre")));
                    Some(LoaderVersion {
                        version: ver.to_string(),
                        stable,
                    })
                })
                .collect())
        }
        "forge" => {
            let xml = fetch_text(
                &client,
                "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml",
            )
            .await?;
            let prefix = format!("{}-", mc_version);
            let mut list: Vec<LoaderVersion> = xml_versions(&xml)
                .into_iter()
                .filter_map(|v| {
                    v.strip_prefix(&prefix).map(|rest| LoaderVersion {
                        version: rest.to_string(),
                        stable: true,
                    })
                })
                .collect();
            list.reverse();
            Ok(list)
        }
        "neoforge" => {
            let Some(prefix) = neoforge_prefix(&mc_version) else {
                return Ok(vec![]);
            };
            let xml = fetch_text(
                &client,
                "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml",
            )
            .await?;
            let mut list: Vec<LoaderVersion> = xml_versions(&xml)
                .into_iter()
                .filter(|v| v.starts_with(&prefix))
                .map(|v| {
                    let stable = !(v.contains("beta") || v.contains("alpha"));
                    LoaderVersion { version: v, stable }
                })
                .collect();
            list.reverse();
            Ok(list)
        }
        _ => Ok(vec![]),
    }
}
