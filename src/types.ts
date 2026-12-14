export type Loader = "vanilla" | "fabric" | "quilt" | "forge" | "neoforge";
export type ContentKind = "mod" | "resourcepack" | "shader";
export type Source = "modrinth" | "curseforge";

export const LOADERS: Loader[] = ["fabric", "forge", "neoforge", "quilt", "vanilla"];

export const LOADER_LABEL: Record<Loader, string> = {
  vanilla: "バニラ",
  fabric: "Fabric",
  quilt: "Quilt",
  forge: "Forge",
  neoforge: "NeoForge",
};

export const KIND_LABEL: Record<ContentKind, string> = {
  mod: "Mod",
  resourcepack: "リソースパック",
  shader: "シェーダー",
};

export interface DeviceCodeResponse {
  device_code: string;
  user_code: string;
  verification_uri: string;
  interval: number;
}

export interface MinecraftAccount {
  uuid: string;
  username: string;
  access_token: string;
  refresh_token: string;
}

export interface VersionEntry {
  id: string;
  kind: string;
  release_time: string;
}

export interface LoaderVersion {
  version: string;
  stable: boolean;
}

export interface Instance {
  id: string;
  name: string;
  mc_version: string;
  loader: string;
  loader_version: string;
  ram_mb: number;
  java_path: string;
  created: number;
  icon: string;
}

export interface Progress {
  instance_id: string;
  stage: string;
  current: number;
  total: number;
}

export interface ExitEvent {
  instance_id: string;
  code: number | null;
}

export interface ContentHit {
  source: string;
  id: string;
  title: string;
  description: string;
  icon_url: string;
  downloads: number;
  author: string;
  url: string;
}

export interface InstalledFile {
  name: string;
  size: number;
}

export interface InstallResult {
  installed: string[];
  warnings: string[];
}

export function loaderText(inst: Instance): string {
  const label = LOADER_LABEL[inst.loader as Loader] ?? inst.loader;
  return inst.loader === "vanilla" ? `${label} ${inst.mc_version}` : `${label} ${inst.loader_version} / ${inst.mc_version}`;
}
