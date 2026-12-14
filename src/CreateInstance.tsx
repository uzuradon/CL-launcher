import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { LOADERS, LOADER_LABEL } from "./types";
import type { Instance, Loader, LoaderVersion, VersionEntry } from "./types";

interface Props {
  versions: VersionEntry[];
  onCreated: (inst: Instance) => void;
  onCancel: () => void;
}

export default function CreateInstance({ versions, onCreated, onCancel }: Props) {
  const [name, setName] = useState("");
  const [loader, setLoader] = useState<Loader>("fabric");
  const [showSnapshots, setShowSnapshots] = useState(false);
  const [mc, setMc] = useState("");
  const [loaderVersions, setLoaderVersions] = useState<LoaderVersion[]>([]);
  const [loaderVersion, setLoaderVersion] = useState("");
  const [loadingLv, setLoadingLv] = useState(false);
  const [error, setError] = useState("");
  const [creating, setCreating] = useState(false);

  const list = useMemo(
    () => versions.filter((v) => v.kind === "release" || (showSnapshots && v.kind === "snapshot")),
    [versions, showSnapshots],
  );

  useEffect(() => {
    const first = list[0];
    if (first && !list.some((v) => v.id === mc)) setMc(first.id);
  }, [list, mc]);

  useEffect(() => {
    if (loader === "vanilla" || !mc) {
      setLoaderVersions([]);
      setLoaderVersion("");
      setError("");
      return;
    }
    let cancelled = false;
    setLoadingLv(true);
    setError("");
    invoke<LoaderVersion[]>("get_loader_versions", { loader, mcVersion: mc })
      .then((l) => {
        if (cancelled) return;
        setLoaderVersions(l);
        const pick = l.find((x) => x.stable) ?? l[0];
        setLoaderVersion(pick ? pick.version : "");
        if (l.length === 0) setError("このMinecraftバージョンに対応するローダーが見つかりません");
      })
      .catch((e) => {
        if (cancelled) return;
        setLoaderVersions([]);
        setLoaderVersion("");
        setError(`ローダー一覧を取得できませんでした: ${e}`);
      })
      .finally(() => {
        if (!cancelled) setLoadingLv(false);
      });
    return () => {
      cancelled = true;
    };
  }, [loader, mc]);

  const canCreate = !creating && mc !== "" && (loader === "vanilla" || loaderVersion !== "");

  const handleCreate = async () => {
    setCreating(true);
    setError("");
    try {
      const inst = await invoke<Instance>("create_instance", {
        name: name.trim() || "新しいインスタンス",
        mcVersion: mc,
        loader,
        loaderVersion,
      });
      onCreated(inst);
    } catch (e) {
      setError(`${e}`);
      setCreating(false);
    }
  };

  return (
    <div className="panel">
      <h1>新規インスタンス</h1>
      <p className="muted">インスタンスごとにセーブ・Mod・設定などが完全に別になります。</p>

      <label className="field">
        <span>名前</span>
        <input
          type="text"
          placeholder="インスタンス名"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
      </label>

      <div className="field">
        <span>ローダー</span>
        <div className="seg">
          {LOADERS.map((l) => (
            <button key={l} className={l === loader ? "seg-btn active" : "seg-btn"} onClick={() => setLoader(l)}>
              {LOADER_LABEL[l]}
            </button>
          ))}
        </div>
      </div>

      <label className="field">
        <span>Minecraftバージョン</span>
        <select value={mc} onChange={(e) => setMc(e.target.value)}>
          {list.map((v) => (
            <option key={v.id} value={v.id}>
              {v.id}
            </option>
          ))}
        </select>
        <label className="check">
          <input type="checkbox" checked={showSnapshots} onChange={(e) => setShowSnapshots(e.target.checked)} />
          スナップショットも表示
        </label>
      </label>

      {loader !== "vanilla" && (
        <label className="field">
          <span>{LOADER_LABEL[loader]}のバージョン</span>
          <select
            value={loaderVersion}
            onChange={(e) => setLoaderVersion(e.target.value)}
            disabled={loadingLv || loaderVersions.length === 0}
          >
            {loaderVersions.map((v) => (
              <option key={v.version} value={v.version}>
                {v.version}
                {v.stable ? "" : "  (beta)"}
              </option>
            ))}
          </select>
          {loadingLv && <small className="muted">取得中...</small>}
        </label>
      )}

      {error && <p className="error">{error}</p>}

      <div className="row">
        <button className="primary" onClick={handleCreate} disabled={!canCreate}>
          {creating ? "作成中..." : "作成"}
        </button>
        <button className="ghost" onClick={onCancel} disabled={creating}>
          キャンセル
        </button>
      </div>
    </div>
  );
}
