import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { KIND_LABEL } from "./types";
import type { ContentHit, ContentKind, InstallResult, InstalledFile, Instance, Source } from "./types";

interface Props {
  instance: Instance;
  kind: ContentKind;
  cfKey: string;
}

function formatCount(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(n);
}

function formatSize(n: number): string {
  if (n >= 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(n / 1024))} KB`;
}

export default function ContentPanel({ instance, kind, cfKey }: Props) {
  const [source, setSource] = useState<Source>("modrinth");
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<ContentHit[]>([]);
  const [offset, setOffset] = useState(0);
  const [loading, setLoading] = useState(false);
  const [busyId, setBusyId] = useState("");
  const [message, setMessage] = useState("");
  const [files, setFiles] = useState<InstalledFile[]>([]);

  const blocked = kind === "mod" && instance.loader === "vanilla";

  const loadFiles = async () => {
    try {
      setFiles(await invoke<InstalledFile[]>("list_content", { instanceId: instance.id, kind }));
    } catch (e) {
      setMessage(`${e}`);
    }
  };

  const runSearch = async (reset: boolean) => {
    if (blocked) return;
    setLoading(true);
    setMessage("");
    const nextOffset = reset ? 0 : offset;
    try {
      const list = await invoke<ContentHit[]>("search_content", {
        source,
        kind,
        query,
        mcVersion: instance.mc_version,
        loader: instance.loader,
        offset: nextOffset,
        curseforgeKey: cfKey || null,
      });
      setHits(reset ? list : [...hits, ...list]);
      setOffset(nextOffset + 20);
      if (reset && list.length === 0) setMessage("見つかりませんでした");
    } catch (e) {
      if (reset) setHits([]);
      setMessage(`${e}`);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadFiles();
    runSearch(true);
  }, [source]);

  const handleInstall = async (hit: ContentHit) => {
    setBusyId(hit.id);
    setMessage("");
    try {
      const res = await invoke<InstallResult>("install_content", {
        instanceId: instance.id,
        source: hit.source,
        kind,
        projectId: hit.id,
        curseforgeKey: cfKey || null,
      });
      const warn = res.warnings.length > 0 ? `\n警告: ${res.warnings.join(" / ")}` : "";
      setMessage(`インストールしました: ${res.installed.join(", ")}${warn}`);
      await loadFiles();
    } catch (e) {
      setMessage(`${e}`);
    } finally {
      setBusyId("");
    }
  };

  const handleRemove = async (f: InstalledFile) => {
    if (!window.confirm(`${f.name} を削除しますか?`)) return;
    try {
      await invoke("remove_content", { instanceId: instance.id, kind, fileName: f.name });
      await loadFiles();
    } catch (e) {
      setMessage(`${e}`);
    }
  };

  if (blocked) {
    return <p className="muted">バニラのインスタンスにはModを入れられません。ローダー付きのインスタンスを作成してください。</p>;
  }

  return (
    <div className="content-grid">
      <section className="subcard">
        <h3>
          導入済みの{KIND_LABEL[kind]} ({files.length})
        </h3>
        {files.length === 0 ? (
          <p className="muted">まだありません</p>
        ) : (
          <ul className="file-list">
            {files.map((f) => (
              <li key={f.name}>
                <span className="file-name" title={f.name}>
                  {f.name}
                </span>
                <span className="muted">{formatSize(f.size)}</span>
                <button className="ghost small" onClick={() => handleRemove(f)}>
                  削除
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="subcard">
        <h3>{KIND_LABEL[kind]}を追加</h3>
        <div className="seg">
          <button className={source === "modrinth" ? "seg-btn active" : "seg-btn"} onClick={() => setSource("modrinth")}>
            Modrinth
          </button>
          <button
            className={source === "curseforge" ? "seg-btn active" : "seg-btn"}
            onClick={() => setSource("curseforge")}
          >
            CurseForge
          </button>
        </div>
        <div className="row">
          <input
            type="text"
            placeholder="検索 (空欄で人気順)"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") runSearch(true);
            }}
          />
          <button onClick={() => runSearch(true)} disabled={loading}>
            検索
          </button>
        </div>

        {message && <p className="notice">{message}</p>}

        <ul className="hit-list">
          {hits.map((h) => (
            <li key={`${h.source}-${h.id}`} className="hit">
              {h.icon_url ? <img src={h.icon_url} alt="" /> : <div className="icon-ph" />}
              <div className="hit-title">
                <strong title={h.title}>{h.title}</strong>
                <span className="muted">
                  {h.author} ・ DL {formatCount(h.downloads)}
                </span>
              </div>
              <div className="hit-desc" title={h.description}>
                {h.description}
              </div>
              <div className="hit-actions">
                <button className="primary small" onClick={() => handleInstall(h)} disabled={busyId !== ""}>
                  {busyId === h.id ? "導入中..." : "導入"}
                </button>
                {h.url && (
                  <button className="ghost small" onClick={() => openUrl(h.url)}>
                    ページ
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
        {hits.length > 0 && (
          <button className="ghost" onClick={() => runSearch(false)} disabled={loading}>
            {loading ? "読み込み中..." : "もっと見る"}
          </button>
        )}
        {loading && hits.length === 0 && <p className="muted">読み込み中...</p>}
      </section>
    </div>
  );
}
