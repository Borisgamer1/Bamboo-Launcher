export interface McVersion {
  id: string;
  type: "release" | "snapshot" | "old_beta" | "old_alpha";
  releaseTime: string;
}

export interface VersionMap {
  minecraftVersions: string[];
  fabric: Record<string, string[]>;
  quilt: Record<string, string[]>;
  neoforge: Record<string, string[]>;
  forge: Record<string, string[]>;
}

interface MojangManifestEntry {
  id: string;
  type: string;
  releaseTime: string;
}

interface MojangManifest {
  versions: MojangManifestEntry[];
}

interface FabricGameVersion {
  version: string;
}

interface FabricLoaderVersion {
  version: string;
}

const FETCH_TIMEOUT_MS = 10000;

// `AbortSignal.timeout` shipped in Safari 16 and Chrome 124; where it is
// missing it throws before a request ever leaves the app. A plain controller
// aborts in every WebView that exists.
async function fetchJson<T>(url: string): Promise<T> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), FETCH_TIMEOUT_MS);
  try {
    const res = await fetch(url, { signal: controller.signal });
    if (!res.ok) throw new Error(`HTTP ${res.status} for ${url}`);
    return res.json() as Promise<T>;
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Same two hosts, same order as the core installer (install.rs): one blocked
 * or slow host must not leave the version picker empty.
 */
const MANIFEST_URLS = [
  "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
  "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json",
];

async function fetchManifest(): Promise<MojangManifest> {
  let failure: unknown;
  for (const url of MANIFEST_URLS) {
    try {
      return await fetchJson<MojangManifest>(url);
    } catch (error) {
      failure = error;
    }
  }
  throw failure instanceof Error ? failure : new Error(String(failure));
}

/**
 * Newest stable first, pre-releases after all stable builds. Quilt Meta lists
 * versions newest-first including betas, and every picker uses the first entry
 * as default, so without this a new Quilt instance would silently start on a
 * beta loader.
 */
function compareLoaderVersions(a: string, b: string): number {
  const aPrerelease = a.includes("-");
  const bPrerelease = b.includes("-");
  if (aPrerelease !== bPrerelease) return aPrerelease ? 1 : -1;
  const aParts = a.split(/[.-]/);
  const bParts = b.split(/[.-]/);
  for (let index = 0; index < Math.max(aParts.length, bParts.length); index += 1) {
    const left = Number(aParts[index] ?? 0);
    const right = Number(bParts[index] ?? 0);
    if (!Number.isNaN(left) && !Number.isNaN(right) && left !== right) {
      return right - left;
    }
  }
  return b.localeCompare(a);
}

async function fetchLoaderVersions(kind: "forge" | "neoforge"): Promise<string[]> {
  const api = window.electronAPI;
  const versions = kind === "forge"
    ? await api?.loaders.forgeVersions()
    : await api?.loaders.neoforgeVersions();
  if (versions && versions.length > 0) return versions;
  throw new Error(`No ${kind} version source available`);
}

function nfVersionToMc(parts: string[]): string | null {
  if (parts.length < 2) return null;
  const major = parseInt(parts[0], 10);
  const minor = parseInt(parts[1], 10);
  if (isNaN(major) || isNaN(minor)) return null;
  if (major < 20) return null;

  if (major >= 26) {
    return minor === 0 ? `${major}` : `${major}.${minor}`;
  }

  return minor === 0 ? `1.${major}` : `1.${major}.${minor}`;
}

function parseForgeVersion(full: string): { mcVer: string; build: string } | null {
  const lastDash = full.lastIndexOf("-");
  if (lastDash <= 0) return null;
  const mcVer = full.substring(0, lastDash);
  const build = full.substring(lastDash + 1);
  if (!mcVer || !build) return null;
  return { mcVer, build };
}

function extractForgeBuilds(
  allForgeVersions: string[],
  mcVer: string,
): string[] {
  const builds: string[] = [];
  for (const full of allForgeVersions) {
    const parsed = parseForgeVersion(full);
    if (parsed && parsed.mcVer === mcVer) {
      builds.push(parsed.build);
    }
  }
  // Alphabetisch sortiert stand "9" über "47"; die Zahlenfolge entscheidet.
  return [...new Set(builds)].sort(compareLoaderVersions);
}

const BRIDGE_TIMEOUT_MS = 8000;

/** The core's manifest, or `null` when it is missing, unusable or too slow. */
async function bridgeManifest(): Promise<MojangManifestEntry[] | null> {
  const call = window.electronAPI?.versions?.manifest;
  if (!call) return null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    // The core retries both hosts with long timeouts; a stalled network must
    // not keep the picker spinning for minutes while the WebView could answer.
    const entries = await Promise.race([
      call().catch(() => null),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), BRIDGE_TIMEOUT_MS);
      }),
    ]);
    // Entries without a single release would empty the picker silently.
    return Array.isArray(entries) && entries.some((entry) => entry.type === "release")
      ? entries
      : null;
  } finally {
    clearTimeout(timer);
  }
}

/**
 * The core keeps the same manifest in a six-hour disk cache and serves it over
 * the bridge, so the pickers also fill offline, behind a proxy and in WebViews
 * whose own HTTP is blocked. The direct request stays as the fallback.
 */
async function loadManifestUnbounded(): Promise<MojangManifest> {
  const bridged = await bridgeManifest();
  if (bridged) return { versions: bridged };
  return fetchManifest();
}

const LOAD_BUDGET_MS = 12000;

/**
 * Without a total budget the dialog can spin for 8 s (bridge) + 2 × 10 s
 * (hosts) before it names a reason. A user on a blocked network sees "no
 * versions" long before that, so the manifest gets one deadline.
 */
async function loadManifest(): Promise<MojangManifest> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const deadline = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(
      () => reject(new Error(`Minecraft version manifest did not answer within ${LOAD_BUDGET_MS / 1000} s`)),
      LOAD_BUDGET_MS,
    );
  });
  try {
    return await Promise.race([loadManifestUnbounded(), deadline]);
  } finally {
    clearTimeout(timer);
  }
}

interface LoaderSource {
  game: FabricGameVersion[];
  loader: FabricLoaderVersion[];
}

/**
 * A loader source the pickers can live without. It runs under the same budget
 * as the manifest and resolves to `null` when it fails or runs out of time:
 * waiting for it afterwards would stack another timeout on top of the manifest
 * and keep the dialog spinning long after the version list is ready.
 */
async function guardedSource<T>(name: string, task: Promise<T>): Promise<T | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const deadline = new Promise<null>((resolve) => {
    timer = setTimeout(() => {
      console.warn(`[VersionAPI] ${name} versions timed out`);
      resolve(null);
    }, LOAD_BUDGET_MS);
  });
  try {
    return await Promise.race([
      task.catch(() => {
        console.warn(`[VersionAPI] Failed to fetch ${name} versions`);
        return null;
      }),
      deadline,
    ]);
  } finally {
    clearTimeout(timer);
  }
}

async function loadFabricSource(): Promise<LoaderSource> {
  const [game, loader] = await Promise.all([
    fetchJson<FabricGameVersion[]>("https://meta.fabricmc.net/v2/versions/game"),
    fetchJson<FabricLoaderVersion[]>("https://meta.fabricmc.net/v2/versions/loader"),
  ]);
  return { game, loader };
}

async function loadQuiltSource(): Promise<LoaderSource> {
  const [game, loader] = await Promise.all([
    fetchJson<FabricGameVersion[]>("https://meta.quiltmc.org/v3/versions/game"),
    fetchJson<FabricLoaderVersion[]>("https://meta.quiltmc.org/v3/versions/loader"),
  ]);
  return { game, loader };
}

/** Fabric and Quilt publish the same shape: supported games + loader builds. */
function buildLoaderMap(
  releases: string[],
  source: LoaderSource | null,
): Record<string, string[]> {
  const map: Record<string, string[]> = {};
  if (!source) return map;
  const supported = new Set(source.game.map((v) => v.version));
  const allLoaderVersions = source.loader.map((l) => l.version).sort(compareLoaderVersions);
  for (const mcVer of releases) {
    if (supported.has(mcVer)) map[mcVer] = allLoaderVersions;
  }
  return map;
}

function buildNeoForgeMap(
  releaseSet: Set<string>,
  versions: string[] | null,
): Record<string, string[]> {
  const map: Record<string, string[]> = {};
  if (!versions) return map;
  for (const full of versions) {
    const mcVer = nfVersionToMc(full.split("."));
    if (mcVer && releaseSet.has(mcVer)) {
      (map[mcVer] ??= []).push(full);
    }
  }
  for (const builds of Object.values(map)) builds.sort(compareLoaderVersions);
  return map;
}

function buildForgeMap(
  releases: string[],
  versions: string[] | null,
): Record<string, string[]> {
  const map: Record<string, string[]> = {};
  if (!versions) return map;
  for (const mcVer of releases) {
    const builds = extractForgeBuilds(versions, mcVer);
    if (builds.length > 0) map[mcVer] = builds;
  }
  return map;
}

export async function fetchVersionMap(): Promise<VersionMap> {
  // The four loader sources do not need the manifest, so they start now and
  // share its budget instead of running one after another.
  const sources = Promise.all([
    guardedSource("Fabric", loadFabricSource()),
    guardedSource("Quilt", loadQuiltSource()),
    guardedSource("NeoForge", fetchLoaderVersions("neoforge")),
    guardedSource("Forge", fetchLoaderVersions("forge")),
  ]);

  const manifest = await loadManifest();

  const releases: string[] = manifest.versions
    .filter((v) => v.type === "release")
    .sort((a, b) => new Date(b.releaseTime).getTime() - new Date(a.releaseTime).getTime())
    .map((v) => v.id);

  // A manifest without releases is a broken answer, not an empty picker. The
  // dialog shows the message and offers a retry instead of a silent "none".
  if (releases.length === 0) {
    throw new Error("Minecraft version manifest contains no release versions");
  }

  const releaseSet = new Set(releases);
  const [fabricSource, quiltSource, neoforgeVersions, forgeVersions] = await sources;

  return {
    minecraftVersions: releases,
    fabric: buildLoaderMap(releases, fabricSource),
    quilt: buildLoaderMap(releases, quiltSource),
    neoforge: buildNeoForgeMap(releaseSet, neoforgeVersions),
    forge: buildForgeMap(releases, forgeVersions),
  };
}
