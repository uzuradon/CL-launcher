import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import CreateInstance from "./CreateInstance";
import InstanceView from "./InstanceView";
import InstIcon from "./InstIcon";
import type {
  DeviceCodeResponse,
  ExitEvent,
  Instance,
  MinecraftAccount,
  Progress,
  VersionEntry,
} from "./types";
import "./App.css";

type View = "instance" | "create" | "settings";
type RunState = "preparing" | "running";

function load<T>(key: string, fallback: T): T {
  try {
    const v = localStorage.getItem(key);
    return v === null ? fallback : (JSON.parse(v) as T);
  } catch {
    return fallback;
  }
}

export default function App() {
  const [accounts, setAccounts] = useState<MinecraftAccount[]>([]);
  const [activeUuid, setActiveUuid] = useState<string>(() => load("activeUuid", ""));
  const [instances, setInstances] = useState<Instance[]>([]);
  const [selectedId, setSelectedId] = useState<string>(() => load("selectedId", ""));
  const [view, setView] = useState<View>("instance");
  const [versions, setVersions] = useState<VersionEntry[]>([]);
  const [runState, setRunState] = useState<Record<string, RunState>>({});
  const [progress, setProgress] = useState<Record<string, Progress>>({});
  const [messages, setMessages] = useState<Record<string, string>>({});
  const [cfKey, setCfKey] = useState<string>(() => load("cfKey", ""));
  const [userCode, setUserCode] = useState("");
  const [status, setStatus] = useState("");

  useEffect(() => {
    try {
      localStorage.setItem("activeUuid", JSON.stringify(activeUuid));
      localStorage.setItem("selectedId", JSON.stringify(selectedId));
      localStorage.setItem("cfKey", JSON.stringify(cfKey));
    } catch {
      // ignore
    }
  }, [activeUuid, selectedId, cfKey]);

  const loadAccounts = async () => {
    const list = await invoke<MinecraftAccount[]>("get_saved_accounts");
    setAccounts(list);
    setActiveUuid((cur) => (list.some((a) => a.uuid === cur) ? cur : (list[0]?.uuid ?? "")));
  };

  const loadInstances = async () => {
    const list = await invoke<Instance[]>("list_instances");
    setInstances(list);
    setSelectedId((cur) => (list.some((i) => i.id === cur) ? cur : (list[0]?.id ?? "")));
  };

  useEffect(() => {
    loadAccounts();
    loadInstances();
    invoke<VersionEntry[]>("get_versions")
      .then(setVersions)
      .catch((e) => setStatus(`バージョン一覧を取得できませんでした(オフライン?): ${e}`));
  }, []);

  useEffect(() => {
    const subs = [
      listen<Progress>("launch-progress", (e) =>
        setProgress((p) => ({ ...p, [e.payload.instance_id]: e.payload })),
      ),
      listen<ExitEvent>("game-exit", (e) => {
        const id = e.payload.instance_id;
        setRunState((s) => {
          const next = { ...s };
          delete next[id];
          return next;
        });
        setProgress((p) => {
          const next = { ...p };
          delete next[id];
          return next;
        });
        setMessages((m) => ({
          ...m,
          [id]:
            e.payload.code === 0
              ? "ゲームを終了しました"
              : `ゲームが終了しました(終了コード: ${e.payload.code ?? "不明"})。フォルダ内の azura_last.log や logs/latest.log を確認してください`,
        }));
      }),
    ];
    return () => {
      subs.forEach((p) => p.then((un) => un()));
    };
  }, []);

  const selected = instances.find((i) => i.id === selectedId);

  const handlePlay = async (inst: Instance) => {
    if (!activeUuid) return;
    setRunState((s) => ({ ...s, [inst.id]: "preparing" }));
    setMessages((m) => ({ ...m, [inst.id]: "" }));
    try {
      await invoke("launch_instance", { instanceId: inst.id, uuid: activeUuid });
      setRunState((s) => ({ ...s, [inst.id]: "running" }));
      setProgress((p) => {
        const next = { ...p };
        delete next[inst.id];
        return next;
      });
      setMessages((m) => ({ ...m, [inst.id]: "起動しました" }));
    } catch (e) {
      setRunState((s) => {
        const next = { ...s };
        delete next[inst.id];
        return next;
      });
      setProgress((p) => {
        const next = { ...p };
        delete next[inst.id];
        return next;
      });
      setMessages((m) => ({ ...m, [inst.id]: `エラー: ${e}` }));
    }
  };

  const handleLogin = async () => {
    try {
      setStatus("認証コードを取得中...");
      const res = await invoke<DeviceCodeResponse>("start_ms_login");
      setUserCode(res.user_code);
      setStatus("ブラウザを開きました。表示されたコードを入力してください");
      await openUrl(res.verification_uri);
      const account = await invoke<MinecraftAccount>("complete_ms_login", {
        deviceCode: res.device_code,
        interval: res.interval,
      });
      setUserCode("");
      setStatus(`ログイン成功: ${account.username}`);
      setActiveUuid(account.uuid);
      await loadAccounts();
    } catch (e) {
      setUserCode("");
      setStatus(`エラー: ${e}`);
    }
  };

  const handleRemoveAccount = async () => {
    const acc = accounts.find((a) => a.uuid === activeUuid);
    if (!acc) return;
    if (!window.confirm(`${acc.username} を削除しますか?`)) return;
    try {
      await invoke("remove_account", { uuid: acc.uuid });
      await loadAccounts();
    } catch (e) {
      setStatus(`エラー: ${e}`);
    }
  };

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand">CL Launcher</div>

        <div className="inst-list">
          {instances.map((inst) => (
            <button
              key={inst.id}
              className={view === "instance" && inst.id === selectedId ? "inst-item active" : "inst-item"}
              onClick={() => {
                setSelectedId(inst.id);
                setView("instance");
              }}
            >
              <InstIcon icon={inst.icon} name={inst.name} />
              <span className="inst-name">
                {runState[inst.id] === "running" && <span className="dot" />}
                {inst.name}
              </span>
            </button>
          ))}
          {instances.length === 0 && <p className="muted pad">インスタンスがありません</p>}
        </div>

        <button className="primary" onClick={() => setView("create")}>
          ＋ 新規インスタンス
        </button>

        <div className="account">
          {accounts.length === 0 ? (
            <p className="muted">アカウント未ログイン</p>
          ) : (
            <div className="row">
              <select value={activeUuid} onChange={(e) => setActiveUuid(e.target.value)}>
                {accounts.map((a) => (
                  <option key={a.uuid} value={a.uuid}>
                    {a.username}
                  </option>
                ))}
              </select>
              <button className="ghost small" onClick={handleRemoveAccount}>
                削除
              </button>
            </div>
          )}
          <button onClick={handleLogin} disabled={userCode !== ""}>
            Microsoftアカウントを追加
          </button>
          {userCode && (
            <div className="code-box">
              <strong>{userCode}</strong>
              <button className="ghost small" onClick={() => navigator.clipboard.writeText(userCode)}>
                コピー
              </button>
            </div>
          )}
          {status && <p className="status small-text">{status}</p>}
          <button className="ghost" onClick={() => setView("settings")}>
            設定
          </button>
        </div>
      </aside>

      <main className="content">
        {view === "create" ? (
          <CreateInstance
            versions={versions}
            onCancel={() => setView("instance")}
            onCreated={async (inst) => {
              await loadInstances();
              setSelectedId(inst.id);
              setView("instance");
            }}
          />
        ) : view === "settings" ? (
          <div className="panel">
            <h1>設定</h1>
            <label className="field">
              <span>CurseForge APIキー</span>
              <input
                type="text"
                placeholder="CurseForgeから取得したAPIキー"
                value={cfKey}
                onChange={(e) => setCfKey(e.target.value)}
              />
            </label>
            <p className="muted">
              CurseForgeの検索・導入には、自分のAPIキーが必要です(無料)。Modrinthはキー不要で使えます。
            </p>
            <div className="row">
              <button onClick={() => openUrl("https://console.curseforge.com/")}>APIキーを取得するページを開く</button>
            </div>
          </div>
        ) : selected ? (
          <InstanceView
            key={selected.id}
            instance={selected}
            hasAccount={activeUuid !== ""}
            state={runState[selected.id]}
            progress={progress[selected.id]}
            message={messages[selected.id] ?? ""}
            cfKey={cfKey}
            onPlay={() => handlePlay(selected)}
            onChanged={loadInstances}
            onDeleted={loadInstances}
          />
        ) : (
          <div className="panel">
            <h1>ようこそ</h1>
            <p className="muted">左下の「＋ 新規インスタンス」から最初のインスタンスを作成してください。</p>
          </div>
        )}
      </main>
    </div>
  );
}
