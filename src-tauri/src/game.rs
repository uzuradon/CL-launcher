use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Stdio,
};
use tauri::{AppHandle, Emitter};

use crate::{
    auth,
    instances::{self, Instance},
    util::*,
};

static PREPARE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const MANIFEST_URL: &str = "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json";
const RUNTIME_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const ASSET_BASE: &str = "https://resources.download.minecraft.net";

#[derive(Serialize)]
pub struct VersionEntry {
    pub id: String,
    pub kind: String,
    pub release_time: String,
}

#[derive(Serialize, Clone)]
struct ExitEvent {
    instance_id: String,
    code: Option<i32>,
}

fn read_json_file(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

fn os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

fn rules_allow(rules: Option<&Value>) -> bool {
    let Some(rules) = rules.and_then(|r| r.as_array()) else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        let action = rule["action"].as_str().unwrap_or("allow");
        let mut matches = true;
        if let Some(os) = rule.get("os") {
            if let Some(n) = os["name"].as_str() {
                if n != os_name() {
                    matches = false;
                }
            }
            if let Some(a) = os["arch"].as_str() {
                if !(a == "x86" && cfg!(target_pointer_width = "32")) {
                    matches = false;
                }
            }
        }
        if rule.get("features").is_some() {
            matches = false;
        }
        if matches {
            allowed = action == "allow";
        }
    }
    allowed
}

fn replace_vars(s: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = s.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("${{{}}}", k), v);
    }
    out
}

fn collect_args(list: Option<&Value>, vars: &HashMap<&str, String>) -> Vec<String> {
    let mut out = Vec::new();
    for a in list.and_then(|l| l.as_array()).into_iter().flatten() {
        match a {
            Value::String(s) => out.push(replace_vars(s, vars)),
            Value::Object(_) => {
                if !rules_allow(a.get("rules")) {
                    continue;
                }
                match &a["value"] {
                    Value::String(s) => out.push(replace_vars(s, vars)),
                    Value::Array(arr) => {
                        for v in arr {
                            if let Some(s) = v.as_str() {
                                out.push(replace_vars(s, vars));
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

fn lib_key(lib: &Value) -> String {
    let name = lib["name"].as_str().unwrap_or_default();
    let base = name.split('@').next().unwrap_or_default();
    let p: Vec<&str> = base.split(':').collect();
    if p.len() >= 4 {
        format!("{}:{}:{}", p[0], p[1], p[3])
    } else if p.len() >= 2 {
        format!("{}:{}", p[0], p[1])
    } else {
        name.to_string()
    }
}

fn merge_versions(parent: Value, child: Value) -> Value {
    let mut out = parent;
    let Some(child_obj) = child.as_object() else {
        return out;
    };
    if !out.is_object() {
        return child;
    }

    let mut libs: Vec<Value> = child_obj
        .get("libraries")
        .and_then(|l| l.as_array())
        .cloned()
        .unwrap_or_default();
    let keys: HashSet<String> = libs.iter().map(lib_key).collect();
    for l in out["libraries"].as_array().into_iter().flatten() {
        if !keys.contains(&lib_key(l)) {
            libs.push(l.clone());
        }
    }

    let has_args = out.get("arguments").is_some() || child_obj.contains_key("arguments");
    let mut merged_args = serde_json::Map::new();
    for section in ["jvm", "game"] {
        let mut list: Vec<Value> = out["arguments"][section].as_array().cloned().unwrap_or_default();
        if let Some(c) = child_obj
            .get("arguments")
            .and_then(|a| a.get(section))
            .and_then(|v| v.as_array())
        {
            list.extend(c.iter().cloned());
        }
        merged_args.insert(section.to_string(), Value::Array(list));
    }

    let out_obj = out.as_object_mut().unwrap();
    for (k, v) in child_obj {
        match k.as_str() {
            "libraries" | "arguments" | "inheritsFrom" => {}
            _ => {
                out_obj.insert(k.clone(), v.clone());
            }
        }
    }
    out_obj.insert("libraries".to_string(), Value::Array(libs));
    if has_args {
        out_obj.insert("arguments".to_string(), Value::Object(merged_args));
    }
    out
}

fn load_merged(root: &Path, id: &str, depth: u32) -> Result<Value, String> {
    let path = root.join("versions").join(id).join(format!("{}.json", id));
    let child = read_json_file(&path)?;
    match child["inheritsFrom"].as_str() {
        Some(parent_id) if depth < 5 => {
            let parent = load_merged(root, parent_id, depth + 1)?;
            Ok(merge_versions(parent, child))
        }
        _ => Ok(child),
    }
}

fn maven_path(name: &str) -> Option<String> {
    let (coords, ext) = match name.split_once('@') {
        Some((c, e)) => (c, e),
        None => (name, "jar"),
    };
    let p: Vec<&str> = coords.split(':').collect();
    if p.len() < 3 {
        return None;
    }
    let group = p[0].replace('.', "/");
    let file = if p.len() >= 4 {
        format!("{}-{}-{}.{}", p[1], p[2], p[3], ext)
    } else {
        format!("{}-{}.{}", p[1], p[2], ext)
    };
    Some(format!("{}/{}/{}/{}", group, p[1], p[2], file))
}

fn collect_libraries(version: &Value, libs_dir: &Path) -> (Vec<Task>, Vec<PathBuf>, Vec<PathBuf>) {
    let mut tasks = Vec::new();
    let mut classpath: Vec<PathBuf> = Vec::new();
    let mut native_jars = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for lib in version["libraries"].as_array().into_iter().flatten() {
        if !rules_allow(lib.get("rules")) {
            continue;
        }
        let downloads = &lib["downloads"];
        let artifact = downloads.get("artifact").filter(|a| a.is_object());

        if let Some(art) = artifact {
            if let Some(path) = art["path"].as_str() {
                let dest = libs_dir.join(path);
                if seen.insert(dest.clone()) {
                    if let Some(t) = task_from(art, dest.clone()) {
                        tasks.push(t);
                    }
                    classpath.push(dest);
                }
            }
        } else if downloads.get("classifiers").is_none() && lib.get("natives").is_none() {
            if let Some(path) = lib["name"].as_str().and_then(maven_path) {
                let dest = libs_dir.join(&path);
                if seen.insert(dest.clone()) {
                    let base = match lib["url"].as_str() {
                        Some("") => None,
                        Some(u) => Some(u.to_string()),
                        None => Some("https://libraries.minecraft.net/".to_string()),
                    };
                    if let Some(base) = base {
                        let sep = if base.ends_with('/') { "" } else { "/" };
                        tasks.push(Task {
                            url: format!("{}{}{}", base, sep, path),
                            dest: dest.clone(),
                            size: lib["size"].as_u64(),
                            sha1: lib["sha1"].as_str().map(String::from),
                        });
                    }
                    classpath.push(dest);
                }
            }
        }

        if let Some(classifier) = lib["natives"][os_name()].as_str() {
            let arch = if cfg!(target_pointer_width = "32") { "32" } else { "64" };
            let classifier = classifier.replace("${arch}", arch);
            if let Some(art) = downloads["classifiers"].get(classifier.as_str()) {
                if let Some(path) = art["path"].as_str() {
                    let dest = libs_dir.join(path);
                    if seen.insert(dest.clone()) {
                        if let Some(t) = task_from(art, dest.clone()) {
                            tasks.push(t);
                        }
                    }
                    native_jars.push(dest);
                }
            }
        }
    }
    (tasks, classpath, native_jars)
}

fn extract_natives(jars: &[PathBuf], dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for jar in jars {
        let file = fs::File::open(jar).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().to_string();
            if entry.is_dir() || name.starts_with("META-INF") {
                continue;
            }
            let Some(fname) = Path::new(&name).file_name() else {
                continue;
            };
            let out = dir.join(fname);
            if out.exists() {
                continue;
            }
            let mut f = fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn runtime_platform() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "windows-x64"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "windows-arm64"
    } else if cfg!(all(target_os = "windows", target_arch = "x86")) {
        "windows-x86"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "mac-os-arm64"
    } else if cfg!(target_os = "macos") {
        "mac-os"
    } else {
        "linux"
    }
}

fn java_bin(runtime_dir: &Path) -> PathBuf {
    if cfg!(target_os = "windows") {
        runtime_dir.join("bin").join("java.exe")
    } else if cfg!(target_os = "macos") {
        runtime_dir.join("jre.bundle/Contents/Home/bin/java")
    } else {
        runtime_dir.join("bin/java")
    }
}

async fn ensure_runtime(
    app: &AppHandle,
    client: &reqwest::Client,
    root: &Path,
    inst_id: &str,
    component: &str,
) -> Result<PathBuf, String> {
    let dir = root.join("runtime").join(component);
    let bin = java_bin(&dir);
    let marker = dir.join(".installed");
    if marker.exists() && bin.exists() {
        return Ok(bin);
    }

    report(app, inst_id, "Javaの情報を取得中", 0, 0);
    let all = fetch_json(client, RUNTIME_URL).await?;
    let manifest_url = all[runtime_platform()][component][0]["manifest"]["url"]
        .as_str()
        .ok_or_else(|| {
            format!(
                "このPC用のJava({})が見つかりません。インスタンス設定でJavaのパスを指定してください",
                component
            )
        })?
        .to_string();
    let manifest = fetch_json(client, &manifest_url).await?;

    let mut tasks = Vec::new();
    for (path, f) in manifest["files"].as_object().into_iter().flatten() {
        let dest = dir.join(path);
        match f["type"].as_str() {
            Some("directory") => {
                fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            }
            Some("file") => {
                if let Some(t) = task_from(&f["downloads"]["raw"], dest) {
                    tasks.push(t);
                }
            }
            _ => {}
        }
    }
    run_downloads(app, client, inst_id, "Javaをダウンロード中", tasks).await?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(&marker, "ok").map_err(|e| e.to_string())?;
    Ok(bin)
}

async fn resolve_java(
    app: &AppHandle,
    client: &reqwest::Client,
    root: &Path,
    inst: &Instance,
    vanilla: &Value,
) -> Result<PathBuf, String> {
    let p = inst.java_path.trim();
    if !p.is_empty() {
        return Ok(PathBuf::from(p));
    }
    let component = vanilla["javaVersion"]["component"]
        .as_str()
        .unwrap_or("jre-legacy")
        .to_string();
    ensure_runtime(app, client, root, &inst.id, &component).await
}

async fn ensure_version_json(client: &reqwest::Client, root: &Path, id: &str) -> Result<Value, String> {
    let dir = root.join("versions").join(id);
    let path = dir.join(format!("{}.json", id));
    if path.exists() {
        return read_json_file(&path);
    }
    let manifest = fetch_json(client, MANIFEST_URL).await?;
    let url = manifest["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["id"].as_str() == Some(id))
        .and_then(|v| v["url"].as_str())
        .ok_or("そのMinecraftバージョンが見つかりません")?
        .to_string();
    let bytes = fetch_bytes(client, &url).await?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

fn find_installed_forge(root: &Path, inst: &Instance) -> Option<String> {
    let dir = root.join("versions");
    let lv = inst.loader_version.to_lowercase();
    for entry in fs::read_dir(&dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if !lower.contains(&lv) {
            continue;
        }
        let kind_ok = if inst.loader == "neoforge" {
            lower.contains("neoforge")
        } else {
            lower.contains("forge") && !lower.contains("neoforge") && lower.contains(&inst.mc_version.to_lowercase())
        };
        if kind_ok && dir.join(&name).join(format!("{}.json", name)).exists() {
            return Some(name);
        }
    }
    None
}

async fn install_forge(
    app: &AppHandle,
    client: &reqwest::Client,
    root: &Path,
    inst: &Instance,
    java: &Path,
) -> Result<(), String> {
    let (url, file) = if inst.loader == "forge" {
        let full = format!("{}-{}", inst.mc_version, inst.loader_version);
        (
            format!(
                "https://maven.minecraftforge.net/net/minecraftforge/forge/{0}/forge-{0}-installer.jar",
                full
            ),
            format!("forge-{}-installer.jar", full),
        )
    } else {
        (
            format!(
                "https://maven.neoforged.net/releases/net/neoforged/neoforge/{0}/neoforge-{0}-installer.jar",
                inst.loader_version
            ),
            format!("neoforge-{}-installer.jar", inst.loader_version),
        )
    };
    let dest = root.join("installers").join(&file);
    run_downloads(
        app,
        client,
        &inst.id,
        "ローダーのインストーラーをダウンロード中",
        vec![Task {
            url,
            dest: dest.clone(),
            size: None,
            sha1: None,
        }],
    )
    .await?;

    let profiles = root.join("launcher_profiles.json");
    if !profiles.exists() {
        fs::write(&profiles, "{\"profiles\":{}}").map_err(|e| e.to_string())?;
    }

    report(app, &inst.id, "ローダーをインストール中(数分かかることがあります)", 0, 0);
    let logs = root.join("logs");
    fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    let log_path = logs.join(format!("installer_{}.log", file));
    let log = fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;

    let mut cmd = tokio::process::Command::new(java);
    cmd.arg("-jar")
        .arg(&dest)
        .arg("--installClient")
        .arg(root)
        .current_dir(root)
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log2));
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);

    let status = cmd
        .status()
        .await
        .map_err(|e| format!("インストーラーを実行できませんでした: {}", e))?;
    if !status.success() {
        let text = fs::read_to_string(&log_path).unwrap_or_default();
        let tail: String = text
            .chars()
            .rev()
            .take(600)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(format!("ローダーのインストールに失敗しました: {}", tail));
    }
    Ok(())
}

async fn ensure_loader(
    app: &AppHandle,
    client: &reqwest::Client,
    root: &Path,
    inst: &Instance,
    java: &Path,
) -> Result<String, String> {
    match inst.loader.as_str() {
        "fabric" | "quilt" => {
            let (base, prefix) = if inst.loader == "fabric" {
                ("https://meta.fabricmc.net/v2", "fabric-loader")
            } else {
                ("https://meta.quiltmc.org/v3", "quilt-loader")
            };
            let guess = format!("{}-{}-{}", prefix, inst.loader_version, inst.mc_version);
            let guess_path = root.join("versions").join(&guess).join(format!("{}.json", guess));
            if guess_path.exists() {
                return Ok(guess);
            }
            report(app, &inst.id, "ローダー情報を取得中", 0, 0);
            let url = format!(
                "{}/versions/loader/{}/{}/profile/json",
                base, inst.mc_version, inst.loader_version
            );
            let bytes = fetch_bytes(client, &url).await?;
            let json: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let id = json["id"].as_str().unwrap_or(&guess).to_string();
            let dir = root.join("versions").join(&id);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            fs::write(dir.join(format!("{}.json", id)), &bytes).map_err(|e| e.to_string())?;
            Ok(id)
        }
        "forge" | "neoforge" => {
            if let Some(id) = find_installed_forge(root, inst) {
                return Ok(id);
            }
            install_forge(app, client, root, inst, java).await?;
            find_installed_forge(root, inst)
                .ok_or_else(|| "インストール後にローダーのバージョンが見つかりませんでした".to_string())
        }
        _ => Ok(inst.mc_version.clone()),
    }
}

#[tauri::command]
pub async fn get_versions() -> Result<Vec<VersionEntry>, String> {
    let client = http()?;
    let manifest = fetch_json(&client, MANIFEST_URL).await?;
    Ok(manifest["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| VersionEntry {
            id: v["id"].as_str().unwrap_or_default().to_string(),
            kind: v["type"].as_str().unwrap_or_default().to_string(),
            release_time: v["releaseTime"].as_str().unwrap_or_default().to_string(),
        })
        .collect())
}

#[tauri::command]
pub async fn launch_instance(app: AppHandle, instance_id: String, uuid: String) -> Result<(), String> {
    let inst = instances::load_instance(&app, &instance_id)?;
    let game_dir = instances::instance_dir(&app, &instance_id)?;
    fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;
    let root = root_dir(&app)?;
    let client = http()?;
    let ram = inst.ram_mb.clamp(512, 65536);

    report(&app, &inst.id, "準備の順番を待っています", 0, 0);
    let _guard = PREPARE_LOCK.lock().await;

    report(&app, &inst.id, "アカウントを確認中", 0, 0);
    let account = auth::refresh_account(&app, &uuid).await?;

    report(&app, &inst.id, "バージョン情報を取得中", 0, 0);
    let vanilla = ensure_version_json(&client, &root, &inst.mc_version).await?;
    let java = resolve_java(&app, &client, &root, &inst, &vanilla).await?;

    let vanilla_jar = root
        .join("versions")
        .join(&inst.mc_version)
        .join(format!("{}.jar", inst.mc_version));
    let jar_task = task_from(&vanilla["downloads"]["client"], vanilla_jar.clone())
        .ok_or("クライアントjarのURLがありません")?;
    run_downloads(&app, &client, &inst.id, "ゲーム本体をダウンロード中", vec![jar_task]).await?;

    let launch_id = ensure_loader(&app, &client, &root, &inst, &java).await?;
    let version = load_merged(&root, &launch_id, 0)?;

    let libs_dir = root.join("libraries");
    let (lib_tasks, mut classpath, native_jars) = collect_libraries(&version, &libs_dir);
    run_downloads(&app, &client, &inst.id, "ライブラリをダウンロード中", lib_tasks).await?;
    classpath.push(vanilla_jar);

    let natives_dir = root.join("versions").join(&launch_id).join("natives");
    extract_natives(&native_jars, &natives_dir)?;

    let assets_root = root.join("assets");
    let ai = &version["assetIndex"];
    let ai_id = ai["id"].as_str().ok_or("アセット情報がありません")?.to_string();
    let ai_path = assets_root.join("indexes").join(format!("{}.json", ai_id));
    let ai_task = task_from(ai, ai_path.clone()).ok_or("アセットインデックスのURLがありません")?;
    run_downloads(&app, &client, &inst.id, "アセット情報を取得中", vec![ai_task]).await?;
    let index = read_json_file(&ai_path)?;
    if index["map_to_resources"].as_bool() == Some(true) || index["virtual"].as_bool() == Some(true) {
        return Err("Minecraft 1.6より古いバージョンには未対応です".to_string());
    }
    let mut asset_tasks = Vec::new();
    for (_, obj) in index["objects"].as_object().into_iter().flatten() {
        let Some(hash) = obj["hash"].as_str() else {
            continue;
        };
        if hash.len() < 2 {
            continue;
        }
        let prefix = &hash[..2];
        asset_tasks.push(Task {
            url: format!("{}/{}/{}", ASSET_BASE, prefix, hash),
            dest: assets_root.join("objects").join(prefix).join(hash),
            size: obj["size"].as_u64(),
            sha1: None,
        });
    }
    run_downloads(&app, &client, &inst.id, "アセットをダウンロード中", asset_tasks).await?;

    let mut extra_jvm: Vec<String> = Vec::new();
    let log_cfg = &version["logging"]["client"];
    if let Some(file) = log_cfg.get("file") {
        if let Some(id) = file["id"].as_str() {
            let dest = assets_root.join("log_configs").join(id);
            if let Some(t) = task_from(file, dest.clone()) {
                run_downloads(&app, &client, &inst.id, "ログ設定をダウンロード中", vec![t]).await?;
            }
            if let Some(arg) = log_cfg["argument"].as_str() {
                extra_jvm.push(arg.replace("${path}", &dest.to_string_lossy()));
            }
        }
    }

    let sep = if cfg!(target_os = "windows") { ";" } else { ":" };
    let classpath_str = classpath
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(sep);
    let natives_str = natives_dir.to_string_lossy().to_string();
    let main_class = version["mainClass"]
        .as_str()
        .ok_or("mainClassがありません")?
        .to_string();

    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("auth_player_name", account.username.clone());
    vars.insert("version_name", inst.mc_version.clone());
    vars.insert("game_directory", game_dir.to_string_lossy().to_string());
    vars.insert("assets_root", assets_root.to_string_lossy().to_string());
    vars.insert("game_assets", assets_root.to_string_lossy().to_string());
    vars.insert("assets_index_name", ai_id);
    vars.insert("auth_uuid", account.uuid.clone());
    vars.insert("auth_access_token", account.access_token.clone());
    vars.insert("auth_session", account.access_token.clone());
    vars.insert("clientid", String::new());
    vars.insert("auth_xuid", String::new());
    vars.insert("user_type", "msa".to_string());
    vars.insert("user_properties", "{}".to_string());
    vars.insert(
        "version_type",
        version["type"].as_str().unwrap_or("release").to_string(),
    );
    vars.insert("natives_directory", natives_str.clone());
    vars.insert("launcher_name", "CLLauncher".to_string());
    vars.insert("launcher_version", "0.2.0".to_string());
    vars.insert("classpath", classpath_str.clone());
    vars.insert("classpath_separator", sep.to_string());
    vars.insert("library_directory", libs_dir.to_string_lossy().to_string());

    let (version_jvm, game_args) = if version.get("arguments").is_some() {
        (
            collect_args(version["arguments"].get("jvm"), &vars),
            collect_args(version["arguments"].get("game"), &vars),
        )
    } else {
        (
            vec![
                format!("-Djava.library.path={}", natives_str),
                "-cp".to_string(),
                classpath_str,
            ],
            version["minecraftArguments"]
                .as_str()
                .unwrap_or_default()
                .split_whitespace()
                .map(|s| replace_vars(s, &vars))
                .collect(),
        )
    };

    let mut jvm_args = vec![format!("-Xmx{}M", ram), format!("-Xms{}M", ram.min(512))];
    jvm_args.extend(version_jvm);
    jvm_args.extend(extra_jvm);

    let log_file = fs::File::create(game_dir.join("azura_last.log")).map_err(|e| e.to_string())?;
    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;

    report(&app, &inst.id, "ゲームを起動中", 0, 0);
    let mut cmd = tokio::process::Command::new(&java);
    cmd.args(&jvm_args)
        .arg(&main_class)
        .args(&game_args)
        .current_dir(&game_dir)
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Javaを起動できませんでした({}): {}", java.display(), e))?;

    let app2 = app.clone();
    let id2 = inst.id.clone();
    tauri::async_runtime::spawn(async move {
        let code = child.wait().await.ok().and_then(|s| s.code());
        let _ = app2.emit(
            "game-exit",
            ExitEvent {
                instance_id: id2,
                code,
            },
        );
    });
    Ok(())
}
