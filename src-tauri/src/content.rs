use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    path::Path,
};
use tauri::AppHandle;

use crate::{instances, util::*};

#[derive(Serialize)]
pub struct ContentHit {
    pub source: String,
    pub id: String,
    pub title: String,
    pub description: String,
    pub icon_url: String,
    pub downloads: u64,
    pub author: String,
    pub url: String,
}

#[derive(Serialize, Default)]
pub struct InstallResult {
    pub installed: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
pub struct InstalledFile {
    pub name: String,
    pub size: u64,
}

fn kind_folder(kind: &str) -> Result<&'static str, String> {
    match kind {
        "mod" => Ok("mods"),
        "resourcepack" => Ok("resourcepacks"),
        "shader" => Ok("shaderpacks"),
        _ => Err("不明な種類です".to_string()),
    }
}

fn safe_file_name(name: &str) -> Result<String, String> {
    let fname = Path::new(name)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or_default();
    if fname.is_empty() || fname != name || name == ".." || name == "." {
        return Err("不正なファイル名です".to_string());
    }
    Ok(fname.to_string())
}

fn loader_categories(loader: &str) -> Vec<&'static str> {
    match loader {
        "quilt" => vec!["quilt", "fabric"],
        "fabric" => vec!["fabric"],
        "forge" => vec!["forge"],
        "neoforge" => vec!["neoforge"],
        _ => vec![],
    }
}

fn cf_loader_type(loader: &str) -> Option<u32> {
    match loader {
        "forge" => Some(1),
        "fabric" | "quilt" => Some(4),
        "neoforge" => Some(6),
        _ => None,
    }
}

fn cf_class_id(kind: &str) -> u32 {
    match kind {
        "resourcepack" => 12,
        "shader" => 6552,
        _ => 6,
    }
}

fn require_key(key: Option<String>) -> Result<String, String> {
    key.filter(|k| !k.trim().is_empty())
        .map(|k| k.trim().to_string())
        .ok_or_else(|| "CurseForgeのAPIキーが未設定です。「設定」で入力してください".to_string())
}

async fn cf_get(
    client: &reqwest::Client,
    key: &str,
    path: &str,
    params: &[(&str, String)],
) -> Result<Value, String> {
    let res = client
        .get(format!("https://api.curseforge.com/v1{}", path))
        .header("x-api-key", key)
        .header("Accept", "application/json")
        .query(params)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    if status.as_u16() == 403 || status.as_u16() == 401 {
        return Err("CurseForgeのAPIキーが無効です".to_string());
    }
    if !status.is_success() {
        return Err(format!("CurseForge APIエラー: HTTP {}", status));
    }
    res.json::<Value>().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_content(
    source: String,
    kind: String,
    query: String,
    mc_version: String,
    loader: String,
    offset: u32,
    curseforge_key: Option<String>,
) -> Result<Vec<ContentHit>, String> {
    kind_folder(&kind)?;
    if kind == "mod" && loader == "vanilla" {
        return Err("バニラのインスタンスにはModを入れられません".to_string());
    }
    let client = http()?;
    match source.as_str() {
        "modrinth" => {
            let mut facets: Vec<Value> = vec![
                json!([format!("project_type:{}", kind)]),
                json!([format!("versions:{}", mc_version)]),
            ];
            if kind == "mod" {
                let cats: Vec<Value> = loader_categories(&loader)
                    .iter()
                    .map(|c| json!(format!("categories:{}", c)))
                    .collect();
                facets.push(Value::Array(cats));
            }
            let facets_str = Value::Array(facets).to_string();
            let offset_s = offset.to_string();
            let index = if query.trim().is_empty() { "downloads" } else { "relevance" };
            let res: Value = client
                .get("https://api.modrinth.com/v2/search")
                .query(&[
                    ("query", query.as_str()),
                    ("facets", facets_str.as_str()),
                    ("limit", "20"),
                    ("offset", offset_s.as_str()),
                    ("index", index),
                ])
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            Ok(res["hits"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|h| {
                    let slug = h["slug"].as_str().unwrap_or_default();
                    ContentHit {
                        source: "modrinth".to_string(),
                        id: h["project_id"].as_str().unwrap_or_default().to_string(),
                        title: h["title"].as_str().unwrap_or_default().to_string(),
                        description: h["description"].as_str().unwrap_or_default().to_string(),
                        icon_url: h["icon_url"].as_str().unwrap_or_default().to_string(),
                        downloads: h["downloads"].as_u64().unwrap_or(0),
                        author: h["author"].as_str().unwrap_or_default().to_string(),
                        url: format!("https://modrinth.com/{}/{}", kind, slug),
                    }
                })
                .collect())
        }
        "curseforge" => {
            let key = require_key(curseforge_key)?;
            let mut params: Vec<(&str, String)> = vec![
                ("gameId", "432".to_string()),
                ("classId", cf_class_id(&kind).to_string()),
                ("gameVersion", mc_version.clone()),
                ("pageSize", "20".to_string()),
                ("index", offset.to_string()),
                ("sortOrder", "desc".to_string()),
            ];
            if query.trim().is_empty() {
                params.push(("sortField", "2".to_string()));
            } else {
                params.push(("searchFilter", query.trim().to_string()));
            }
            if kind == "mod" {
                if let Some(t) = cf_loader_type(&loader) {
                    params.push(("modLoaderType", t.to_string()));
                }
            }
            let res = cf_get(&client, &key, "/mods/search", &params).await?;
            Ok(res["data"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| ContentHit {
                    source: "curseforge".to_string(),
                    id: m["id"].as_u64().unwrap_or(0).to_string(),
                    title: m["name"].as_str().unwrap_or_default().to_string(),
                    description: m["summary"].as_str().unwrap_or_default().to_string(),
                    icon_url: m["logo"]["thumbnailUrl"].as_str().unwrap_or_default().to_string(),
                    downloads: m["downloadCount"].as_f64().unwrap_or(0.0) as u64,
                    author: m["authors"][0]["name"].as_str().unwrap_or_default().to_string(),
                    url: m["links"]["websiteUrl"].as_str().unwrap_or_default().to_string(),
                })
                .collect())
        }
        _ => Err("不明な配信元です".to_string()),
    }
}

async fn modrinth_install_one(
    client: &reqwest::Client,
    dest_dir: &Path,
    kind: &str,
    project_id: &str,
    mc: &str,
    loader: &str,
) -> Result<(String, Vec<String>), String> {
    let mut params: Vec<(&str, String)> = vec![("game_versions", json!([mc]).to_string())];
    if kind == "mod" {
        params.push(("loaders", json!(loader_categories(loader)).to_string()));
    }
    let res: Value = client
        .get(format!("https://api.modrinth.com/v2/project/{}/version", project_id))
        .query(&params)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let versions = res.as_array().cloned().unwrap_or_default();
    let version = versions
        .iter()
        .find(|v| v["version_type"].as_str() == Some("release"))
        .or_else(|| versions.first())
        .ok_or("このバージョン/ローダーに対応するファイルが見つかりません")?;

    let files = version["files"].as_array().cloned().unwrap_or_default();
    let file = files
        .iter()
        .find(|f| f["primary"].as_bool() == Some(true))
        .or_else(|| files.first())
        .ok_or("ダウンロードできるファイルがありません")?;
    let url = file["url"].as_str().ok_or("ファイルのURLがありません")?;
    let filename = safe_file_name(file["filename"].as_str().unwrap_or_default())?;
    download(
        client,
        url,
        &dest_dir.join(&filename),
        file["size"].as_u64(),
        file["hashes"]["sha1"].as_str(),
    )
    .await?;

    let mut deps = Vec::new();
    for d in version["dependencies"].as_array().into_iter().flatten() {
        if d["dependency_type"].as_str() != Some("required") {
            continue;
        }
        if let Some(pid) = d["project_id"].as_str() {
            deps.push(pid.to_string());
        } else if let Some(vid) = d["version_id"].as_str() {
            let v: Result<Value, String> = fetch_json(client, &format!("https://api.modrinth.com/v2/version/{}", vid)).await;
            if let Ok(v) = v {
                if let Some(pid) = v["project_id"].as_str() {
                    deps.push(pid.to_string());
                }
            }
        }
    }
    Ok((filename, deps))
}

async fn modrinth_install(
    client: &reqwest::Client,
    dest_dir: &Path,
    kind: &str,
    project_id: &str,
    mc: &str,
    loader: &str,
    res: &mut InstallResult,
) -> Result<(), String> {
    let mut queue: VecDeque<(String, u32)> = VecDeque::new();
    queue.push_back((project_id.to_string(), 0));
    let mut visited: HashSet<String> = HashSet::new();
    while let Some((pid, depth)) = queue.pop_front() {
        if !visited.insert(pid.clone()) {
            continue;
        }
        match modrinth_install_one(client, dest_dir, kind, &pid, mc, loader).await {
            Ok((filename, deps)) => {
                res.installed.push(filename);
                if depth < 4 {
                    for d in deps {
                        queue.push_back((d, depth + 1));
                    }
                }
            }
            Err(e) => {
                if depth == 0 {
                    return Err(e);
                }
                res.warnings.push(format!("依存関係 {} を入れられませんでした: {}", pid, e));
            }
        }
    }
    Ok(())
}

async fn cf_install_one(
    client: &reqwest::Client,
    key: &str,
    dest_dir: &Path,
    kind: &str,
    mod_id: u64,
    mc: &str,
    loader: &str,
) -> Result<(String, Vec<u64>), String> {
    let mut params: Vec<(&str, String)> = vec![
        ("gameVersion", mc.to_string()),
        ("pageSize", "50".to_string()),
    ];
    if kind == "mod" {
        if let Some(t) = cf_loader_type(loader) {
            params.push(("modLoaderType", t.to_string()));
        }
    }
    let res = cf_get(client, key, &format!("/mods/{}/files", mod_id), &params).await?;
    let mut files: Vec<Value> = res["data"].as_array().cloned().unwrap_or_default();
    if files.is_empty() {
        return Err("このバージョン/ローダーに対応するファイルが見つかりません".to_string());
    }
    files.sort_by(|a, b| {
        let ra = (a["releaseType"].as_u64() == Some(1)) as u8;
        let rb = (b["releaseType"].as_u64() == Some(1)) as u8;
        rb.cmp(&ra).then_with(|| {
            b["fileDate"]
                .as_str()
                .unwrap_or_default()
                .cmp(a["fileDate"].as_str().unwrap_or_default())
        })
    });
    let file = &files[0];
    let url = file["downloadUrl"].as_str().ok_or(
        "このModは作者により外部ランチャーからの配布が許可されていません。CurseForgeのページから手動でダウンロードしてください",
    )?;
    let filename = safe_file_name(file["fileName"].as_str().unwrap_or_default())?;
    let sha1 = file["hashes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|h| h["algo"].as_u64() == Some(1))
        .and_then(|h| h["value"].as_str());
    download(
        client,
        url,
        &dest_dir.join(&filename),
        file["fileLength"].as_u64(),
        sha1,
    )
    .await?;

    let deps = file["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["relationType"].as_u64() == Some(3))
        .filter_map(|d| d["modId"].as_u64())
        .collect();
    Ok((filename, deps))
}

async fn cf_install(
    client: &reqwest::Client,
    key: &str,
    dest_dir: &Path,
    kind: &str,
    mod_id: u64,
    mc: &str,
    loader: &str,
    res: &mut InstallResult,
) -> Result<(), String> {
    let mut queue: VecDeque<(u64, u32)> = VecDeque::new();
    queue.push_back((mod_id, 0));
    let mut visited: HashSet<u64> = HashSet::new();
    while let Some((id, depth)) = queue.pop_front() {
        if !visited.insert(id) {
            continue;
        }
        match cf_install_one(client, key, dest_dir, kind, id, mc, loader).await {
            Ok((filename, deps)) => {
                res.installed.push(filename);
                if depth < 4 {
                    for d in deps {
                        queue.push_back((d, depth + 1));
                    }
                }
            }
            Err(e) => {
                if depth == 0 {
                    return Err(e);
                }
                res.warnings.push(format!("依存関係 {} を入れられませんでした: {}", id, e));
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn install_content(
    app: AppHandle,
    instance_id: String,
    source: String,
    kind: String,
    project_id: String,
    curseforge_key: Option<String>,
) -> Result<InstallResult, String> {
    let inst = instances::load_instance(&app, &instance_id)?;
    let folder = kind_folder(&kind)?;
    if kind == "mod" && inst.loader == "vanilla" {
        return Err("バニラのインスタンスにはModを入れられません".to_string());
    }
    let dest_dir = instances::instance_dir(&app, &instance_id)?.join(folder);
    fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    let client = http()?;
    let mut res = InstallResult::default();
    match source.as_str() {
        "modrinth" => {
            modrinth_install(
                &client,
                &dest_dir,
                &kind,
                &project_id,
                &inst.mc_version,
                &inst.loader,
                &mut res,
            )
            .await?;
        }
        "curseforge" => {
            let key = require_key(curseforge_key)?;
            let id: u64 = project_id.parse().map_err(|_| "不正なIDです".to_string())?;
            cf_install(
                &client,
                &key,
                &dest_dir,
                &kind,
                id,
                &inst.mc_version,
                &inst.loader,
                &mut res,
            )
            .await?;
        }
        _ => return Err("不明な配信元です".to_string()),
    }
    Ok(res)
}

#[tauri::command]
pub fn list_content(app: AppHandle, instance_id: String, kind: String) -> Result<Vec<InstalledFile>, String> {
    let folder = kind_folder(&kind)?;
    let dir = instances::instance_dir(&app, &instance_id)?.join(folder);
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    out.push(InstalledFile {
                        name: entry.file_name().to_string_lossy().to_string(),
                        size: meta.len(),
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

#[tauri::command]
pub fn remove_content(
    app: AppHandle,
    instance_id: String,
    kind: String,
    file_name: String,
) -> Result<(), String> {
    let folder = kind_folder(&kind)?;
    let name = safe_file_name(&file_name)?;
    let path = instances::instance_dir(&app, &instance_id)?.join(folder).join(name);
    fs::remove_file(path).map_err(|e| e.to_string())
}
