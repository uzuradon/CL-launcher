use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, fs, path::PathBuf};
use tauri::{AppHandle, Manager};

const CLIENT_ID: &str = "049fe299-cb3d-48d7-9acd-1e0fb80a872a";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const SCOPE: &str = "XboxLive.signin offline_access";

#[derive(Serialize, Deserialize, Clone)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct MinecraftAccount {
    pub uuid: String,
    pub username: String,
    pub access_token: String,
    pub refresh_token: String,
}

fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .map_err(|e| e.to_string())
}

fn get_accounts_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("accounts.json"))
}

fn load_accounts(app: &AppHandle) -> Result<HashMap<String, MinecraftAccount>, String> {
    let path = get_accounts_file(app)?;
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    Ok(serde_json::from_str(&text).unwrap_or_default())
}

fn save_accounts(app: &AppHandle, accounts: &HashMap<String, MinecraftAccount>) -> Result<(), String> {
    let path = get_accounts_file(app)?;
    let text = serde_json::to_string_pretty(accounts).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

async fn post_json(client: &reqwest::Client, url: &str, body: &Value) -> Result<Value, String> {
    let res = client
        .post(url)
        .header("Accept", "application/json")
        .json(body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    res.json::<Value>().await.map_err(|e| e.to_string())
}

async fn minecraft_login(
    client: &reqwest::Client,
    ms_access: &str,
    ms_refresh: &str,
) -> Result<MinecraftAccount, String> {
    let xbl_body = json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={}", ms_access)
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let xbl_res = post_json(client, "https://user.auth.xboxlive.com/user/authenticate", &xbl_body).await?;
    let xbl_token = xbl_res["Token"].as_str().ok_or("Xbox Liveの認証に失敗しました")?;
    let uhs = xbl_res["DisplayClaims"]["xui"][0]["uhs"]
        .as_str()
        .ok_or("Xbox Liveのユーザー情報(UHS)を取得できませんでした")?;

    let xsts_body = json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let xsts_res = post_json(client, "https://xsts.auth.xboxlive.com/xsts/authorize", &xsts_body).await?;
    let xsts_token = match xsts_res["Token"].as_str() {
        Some(t) => t,
        None => {
            let msg = match xsts_res["XErr"].as_u64() {
                Some(2148916233) => "このMicrosoftアカウントにはXboxアカウントがありません",
                Some(2148916235) => "お住まいの地域ではXbox Liveを利用できません",
                Some(2148916238) => "18歳未満のアカウントはファミリー設定への追加が必要です",
                _ => "XSTS認証に失敗しました",
            };
            return Err(msg.to_string());
        }
    };

    let mc_body = json!({ "identityToken": format!("XBL3.0 x={};{}", uhs, xsts_token) });
    let mc_res = post_json(client, "https://api.minecraftservices.com/authentication/login_with_xbox", &mc_body).await?;
    let mc_token = mc_res["access_token"]
        .as_str()
        .ok_or_else(|| {
            if mc_res.to_string().contains("Invalid app registration") {
                "このアプリ(Azure CLIENT_ID)はMojangに承認されていないため、Minecraftにログインできません。https://aka.ms/AppRegInfo の手順で申請が必要です".to_string()
            } else {
                format!("Minecraft認証に失敗しました: {}", mc_res)
            }
        })?
        .to_string();

    let prof_res: Value = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&mc_token)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let uuid = prof_res["id"]
        .as_str()
        .ok_or("Minecraft Java Editionの購入情報が見つかりません")?
        .to_string();
    let username = prof_res["name"].as_str().unwrap_or("Player").to_string();

    Ok(MinecraftAccount {
        uuid,
        username,
        access_token: mc_token,
        refresh_token: ms_refresh.to_string(),
    })
}

#[tauri::command]
pub async fn start_ms_login() -> Result<DeviceCodeResponse, String> {
    let client = http()?;
    let params = [("client_id", CLIENT_ID), ("scope", SCOPE)];
    let res = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
        .form(&params)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("コード取得失敗: {}", res.text().await.unwrap_or_default()));
    }
    res.json::<DeviceCodeResponse>().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn complete_ms_login(app: AppHandle, device_code: String, interval: u64) -> Result<MinecraftAccount, String> {
    let client = http()?;
    let mut interval = interval.max(1);
    let (ms_access, ms_refresh) = loop {
        tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
        let params = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", CLIENT_ID),
            ("device_code", device_code.as_str()),
        ];
        let json: Value = client
            .post(TOKEN_URL)
            .form(&params)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        if let Some(t) = json["access_token"].as_str() {
            break (
                t.to_string(),
                json["refresh_token"].as_str().unwrap_or("").to_string(),
            );
        }
        match json["error"].as_str() {
            Some("authorization_pending") => {}
            Some("slow_down") => interval += 5,
            Some(err) => return Err(format!("認証エラー: {}", err)),
            None => {}
        }
    };

    let account = minecraft_login(&client, &ms_access, &ms_refresh).await?;
    let mut accounts = load_accounts(&app)?;
    accounts.insert(account.uuid.clone(), account.clone());
    save_accounts(&app, &accounts)?;
    Ok(account)
}

pub async fn refresh_account(app: &AppHandle, uuid: &str) -> Result<MinecraftAccount, String> {
    let mut accounts = load_accounts(app)?;
    let old = accounts.get(uuid).cloned().ok_or("アカウントが見つかりません")?;
    if old.refresh_token.is_empty() {
        return Err("再ログインが必要です。アカウントを追加し直してください".to_string());
    }
    let client = http()?;
    let params = [
        ("grant_type", "refresh_token"),
        ("client_id", CLIENT_ID),
        ("refresh_token", old.refresh_token.as_str()),
        ("scope", SCOPE),
    ];
    let json: Value = client
        .post(TOKEN_URL)
        .form(&params)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let ms_access = json["access_token"].as_str().ok_or_else(|| {
        format!(
            "ログインの更新に失敗しました。アカウントを追加し直してください ({})",
            json["error"].as_str().unwrap_or("unknown")
        )
    })?;
    let ms_refresh = json["refresh_token"].as_str().unwrap_or(old.refresh_token.as_str());

    let account = minecraft_login(&client, ms_access, ms_refresh).await?;
    accounts.insert(account.uuid.clone(), account.clone());
    save_accounts(app, &accounts)?;
    Ok(account)
}

#[tauri::command]
pub fn get_saved_accounts(app: AppHandle) -> Result<Vec<MinecraftAccount>, String> {
    let mut list: Vec<MinecraftAccount> = load_accounts(&app)?.into_values().collect();
    list.sort_by(|a, b| a.username.to_lowercase().cmp(&b.username.to_lowercase()));
    Ok(list)
}

#[tauri::command]
pub fn remove_account(app: AppHandle, uuid: String) -> Result<(), String> {
    let mut accounts = load_accounts(&app)?;
    accounts.remove(&uuid);
    save_accounts(&app, &accounts)
}
