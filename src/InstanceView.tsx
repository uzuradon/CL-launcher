import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import ContentPanel from "./ContentPanel";
import InstIcon from "./InstIcon";
import { KIND_LABEL, loaderText } from "./types";
import type { ContentKind, Instance, Progress } from "./types";

type Tab = ContentKind | "settings";

interface Props {
  instance: Instance;
  hasAccount: boolean;
  state: "preparing" | "running" | undefined;
  progress: Progress | undefined;
  message: string;
  cfKey: string;
  onPlay: () => void;
  onChanged: () => void;
  onDeleted: () => void;
}

export default function InstanceView({
  instance,
  hasAccount,
  state,
  progress,
  message,
  cfKey,
  onPlay,
  onChanged,
  onDeleted,
}: Props) {
  const [tab, setTab] = useState<Tab>(instance.loader === "vanilla" ? "resourcepack" : "mod");
  const [name, setName] = useState(instance.name);
  const [ramMb, setRamMb] = useState(instance.ram_mb);
  const [javaPath, setJavaPath] = useState(instance.java_path);
  const [icon, setIcon] = useState(instance.icon);
  const [saveMsg, setSaveMsg] = useState("");

  const tabs: Tab[] = ["mod", "resourcepack", "shader", "settings"];
  const percent = progress && progress.total > 0 ? Math.round((progress.current / progress.total) * 100) : null;

  const handlePickIcon = (file: File | undefined) => {
    if (!file) return;
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const size = 128;
      const canvas = document.createElement("canvas");
      canvas.width = size;
      canvas.height = size;
      const ctx = canvas.getContext("2d");
      if (ctx) {
        const s = Math.min(img.width, img.height);
        ctx.drawImage(img, (img.width - s) / 2, (img.height - s) / 2, s, s, 0, 0, size, size);
        setIcon(canvas.toDataURL("image/png"));
        setSaveMsg("アイコンを選択しました。「保存」で反映されます");
      }
      URL.revokeObjectURL(url);
    };
    img.onerror = () => {
      URL.revokeObjectURL(url);
      setSaveMsg("画像を読み込めませんでした");
    };
    img.src = url;
  };

  const handleSave = async () => {
    try {
      await invoke("update_instance", {
        instance: { ...instance, name, ram_mb: ramMb, java_path: javaPath, icon },
      });
      setSaveMsg("保存しました");
      onChanged();
    } catch (e) {
      setSaveMsg(`${e}`);
    }
  };

  const handleDelete = async () => {
    if (!window.confirm(`「${instance.name}」を削除しますか? セーブデータやModもすべて消えます。`)) return;
    try {
      await invoke("delete_instance", { instanceId: instance.id });
      onDeleted();
    } catch (e) {
      setSaveMsg(`${e}`);
    }
  };

  const busy = state !== undefined;

  return (
    <div className="panel">
      <div className="inst-header">
        <div className="inst-title">
          <InstIcon icon={instance.icon} name={instance.name} big />
          <div>
            <h1>{instance.name}</h1>
            <p className="muted">{loaderText(instance)}</p>
          </div>
        </div>
        <div className="row">
          <button className="ghost" onClick={() => invoke("open_instance_dir", { instanceId: instance.id })}>
            フォルダを開く
          </button>
          <button className="play" onClick={onPlay} disabled={busy || !hasAccount}>
            {state === "running" ? "プレイ中" : state === "preparing" ? "準備中..." : "プレイ"}
          </button>
        </div>
      </div>

      {!hasAccount && <p className="notice">左下からMicrosoftアカウントを追加すると起動できます</p>}

      {progress && state === "preparing" && (
        <div className="progress">
          <div className="progress-label">
            {progress.stage}
            {progress.total > 0 && ` (${progress.current}/${progress.total})`}
          </div>
          <div className="bar">
            <div
              className={percent === null ? "fill indeterminate" : "fill"}
              style={percent === null ? undefined : { width: `${percent}%` }}
            />
          </div>
        </div>
      )}
      {message && <p className="status">{message}</p>}

      <div className="tabs">
        {tabs.map((t) => (
          <button key={t} className={t === tab ? "tab active" : "tab"} onClick={() => setTab(t)}>
            {t === "settings" ? "設定" : KIND_LABEL[t]}
          </button>
        ))}
      </div>

      {tab === "settings" ? (
        <div className="settings">
          <div className="field">
            <span>アイコン</span>
            <div className="icon-row">
              <InstIcon icon={icon} name={name || instance.name} big />
              <label className="file-btn">
                <input
                  type="file"
                  accept="image/*"
                  onChange={(e) => {
                    handlePickIcon(e.target.files?.[0]);
                    e.target.value = "";
                  }}
                />
                <span className="btn-like">画像を選ぶ</span>
              </label>
              {icon !== "" && (
                <button className="ghost" onClick={() => setIcon("")}>
                  アイコンを削除
                </button>
              )}
            </div>
          </div>
          <label className="field">
            <span>名前</span>
            <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
          </label>
          <label className="field">
            <span>メモリ: {(ramMb / 1024).toFixed(1)} GB</span>
            <input
              type="range"
              min={1024}
              max={16384}
              step={512}
              value={ramMb}
              onChange={(e) => setRamMb(Number(e.target.value))}
            />
          </label>
          <label className="field">
            <span>Javaのパス(空欄で自動)</span>
            <input
              type="text"
              placeholder="例: C:\Program Files\Java\jdk-21\bin\java.exe"
              value={javaPath}
              onChange={(e) => setJavaPath(e.target.value)}
            />
          </label>
          <div className="row">
            <button className="primary" onClick={handleSave}>
              保存
            </button>
            <button className="danger" onClick={handleDelete} disabled={busy}>
              このインスタンスを削除
            </button>
          </div>
          {saveMsg && <p className="status">{saveMsg}</p>}
        </div>
      ) : (
        <ContentPanel key={`${instance.id}-${tab}`} instance={instance} kind={tab} cfKey={cfKey} />
      )}
    </div>
  );
}
