
export type Unsubscribe = () => void

type CurseForgeFailureCode =
  | 'missing-key'
  | 'invalid-key'
  | 'rate-limited'
  | 'http'
  | 'network'

interface CurseForgeFailureReply {
  error: string
  code: CurseForgeFailureCode
  status?: number
  detail?: string
}

interface CurseForgeSearchHit {
  id: number
  classId?: number
  name: string
  slug?: string
  summary?: string
  downloadCount?: number
  rating?: number
  dateCreated?: string
  dateModified?: string
  logo?: { url?: string } | null
  authors?: Array<{ name?: string }>
  categories?: Array<string | { slug?: string; name?: string }>
  latestFiles?: Array<{ gameVersions?: string[] }>
}

type CurseForgeSearchReply =
  | { data: CurseForgeSearchHit[]; pagination: { totalCount: number } }
  | CurseForgeFailureReply

interface CurseForgeProjectReply {
  id?: number
  name?: string
  slug?: string
  summary?: string
  downloadCount?: number
  logo?: { url?: string } | null
  authors?: Array<{ name?: string }>
  fullDescription?: string
  description?: string
}

type CurseForgeProjectResult = CurseForgeProjectReply | CurseForgeFailureReply

interface CurseForgeFileEntry {
  id: number
  displayName?: string
  fileName?: string
  fileDate?: string
  gameVersions?: string[]
  modLoader?: number
  downloadUrl?: string | null
}

type CurseForgeFilesResult = CurseForgeFileEntry[] | CurseForgeFailureReply

export type LogCrashRuleId =
  | 'java-too-old'
  | 'legacy-on-modern-jvm'
  | 'missing-dependency-forge'
  | 'missing-dependency-fabric'
  | 'duplicate-mod'
  | 'mod-resolution-failed'
  | 'mixin-apply-failed'
  | 'out-of-memory'
  | 'graphics-driver'
  | 'corrupt-jar'
  | 'no-class-def'

export type LogReasonCode =
  | `crash.rule-${LogCrashRuleId}`
  | 'crash.no-signal'
  | 'crash.report-stale'
  | 'crash.report-only'
  | 'crash.confidence-low'

export type LogFixAction =
  | { id: string; kind: 'switch-java'; major: number; reason: LogReasonCode }
  | { id: string; kind: 'raise-heap'; toMb: number }
  | { id: string; kind: 'disable-mod'; jar: string; targetDir: string }
  | { id: string; kind: 'install-dependency'; modId: string; versionRange?: string; projectHint?: string }
  | { id: string; kind: 'open-path'; path: string }
  | { id: string; kind: 'open-url'; url: string }

export interface LogAnalysisFinding {
  ruleId: LogCrashRuleId
  confidence: 'certain' | 'likely' | 'possible'
  title: string
  detail: string
  evidence: string[]
  actions: LogFixAction[]
}

export interface LogAnalysisResult {
  id: string
  instanceId: string
  launchId?: string
  truncated: boolean
  findings: LogAnalysisFinding[]
  reasons: LogReasonCode[]
  anchorHits?: number
}

export type LogFixResult =
  | { ok: true; changed: string[]; undoToken?: string; requiresRestart: boolean }
  | { ok: false; code: 'EACCES' | 'ENOENT' | 'LOCKED' | 'INVALID'; message: string }

export interface CoreInstanceRecord {
  id: string
  name: string
  folderName: string
  path: string
  version: string
  loader: string
  loaderVersion: string
  javaPath: string
  minMemory: number
  maxMemory: number
  managed?: boolean
  createdAt: number
  updatedAt: number
  [key: string]: unknown
}

export interface InstanceLaunchSettingsPatch {
  javaPath?: string
  javaMode?: 'auto' | 'pinned'
  maxMemory?: number
  memoryMode?: 'auto' | 'explicit'
  extraJvmArgs?: string[]
  resolution?: { width: number; height: number } | null
}

export interface InstanceFileRecord {
  id: string
  name: string
  version: string
  loader: string
  loaderVersion: string
  javaPath: string
  javaMode?: 'auto' | 'pinned'
  minMemory: number
  maxMemory: number
  memoryMode?: 'auto' | 'explicit'
  extraJvmArgs?: string[]
  resolution?: { width: number; height: number }
  [key: string]: unknown
}

export interface InstanceProfileRecord {
  [key: string]: unknown
}

export interface SettingsSnapshot {
  currentTheme?: string
  lang?: string
  preferences?: unknown
  /** The key itself stays in the core; only its presence reaches the UI. */
  curseForgeApiKeySet?: boolean
  [key: string]: unknown
}

export interface LaunchGamePayload {
  folderName?: string
  profileName: string
  version: string
  ram: number
  modLoader: string
  loaderVersion?: string
  javaPath?: string
  authData?: { type: string; name: string; uuid?: string }
  gameOptions?: Record<string, unknown>
  /** Save folder to open directly; ignored on versions older than 1.20. */
  quickPlayWorld?: string
  extraJvmArgs?: string[]
  resolution?: { width: number; height: number }
}

export interface GameClosedPayload {
  code: number
  profileName: string
  folderName: string
}

export interface LaunchFailedPayload {
  folderName: string
  profileName: string
  message: string
  code?: string
}

export interface LaunchStopPayload {
  folderName: string
  profileName: string
}

export interface CreateInstancePayload {
  folderName: string
  name?: string
  version?: string
  loader?: string
  loaderVersion?: string
  options: Record<string, unknown> & {
    keyBindings?: Record<string, string>
    _mcVersion?: string
    lang?: string
    fullscreen?: boolean
  }
}

export interface CreateInstanceResult {
  success: boolean
  folderName?: string
  path?: string
  created?: boolean
  reason?: string
  keybindCount?: number
  error?: string
}

export interface RenameInstanceResult {
  success: boolean
  newFolderName?: string
  profiles?: unknown
  error?: string
  code?: string
}

export interface RepairProfilePayload {
  loader: string
  loaderVersion: string
  mcVersion: string
  folderName?: string
}

/** Progress while a version is installed or repaired (JSON, JARs, assets, Java). */
export interface InstanceInstallProgress {
  folderName: string
  percent: number
  label: string
}

export interface ChangeInstanceVersionPayload {
  folderName: string
  mcVersion: string
  /** Lowercase loader id: vanilla, fabric, quilt, forge or neoforge. */
  loader: string
  loaderVersion?: string
}

export interface ChangeInstanceVersionResult {
  success: boolean
  error?: string
  code?: string
  mcVersion?: string
  loader?: string
  loaderVersion?: string
  /** Installed launcher profile that matches the target version. */
  versionId?: string
}

export interface JavaVersion {
  path: string
  version: number
  verStr: string
  majorVersion?: number
  arch?: string
  vendor?: string
  source?: string
}

export interface SupportBundleResult {
  file: string
  entries: string[]
  bytes: number
  sanitizedLogFiles: number
}

export interface DialogFilter {
  name: string
  extensions: string[]
}

export interface DialogOpenOptions {
  defaultPath?: string
  properties?: string[]
  filters?: DialogFilter[]
  [key: string]: unknown
}

export interface DialogOpenResult {
  canceled: boolean
  filePaths?: string[]
}

export interface DialogSaveOptions {
  defaultPath?: string
  filters?: DialogFilter[]
  [key: string]: unknown
}

export interface DialogSaveResult {
  canceled: boolean
  filePath?: string
}

export interface InstalledWorldInfo {
  /** Folder created inside the instance's `saves` directory. */
  folderName: string
  path: string
  /** True when an existing world forced a `(2)`-style name instead of overwriting. */
  renamed: boolean
  files?: number
}

export interface DownloadModPayload {
  folderName: string
  profileName: string
  versionId: string
  downloadUrl?: string
  filename: string
  itemType: string
  /** Correlates world-install progress with the footer task bar. */
  taskId?: string
  /** CurseForge file id: the core resolves and verifies it against the API. */
  curseforgeFileId?: number
  /** Store project id; also needed to resolve `curseforgeFileId`. */
  projectId?: string
  /** Store that owns the file, so the ledger records the right source. */
  source?: 'modrinth' | 'curseforge'
  /** Store version id (not the Minecraft version in `versionId`). */
  projectVersionId?: string
  /** Store version number, for update checks after a restart. */
  versionNumber?: string
  /** Project title, used as the world name and as the cached display name. */
  title?: string
  /** Modrinth/CurseForge slug, so links and recognition survive a restart. */
  slug?: string
  /** Project icon, so the content list does not lose it on the next start. */
  iconUrl?: string
}

export interface DownloadModResult {
  success: boolean
  path?: string
  error?: string
  /** Stable failure code; the English UI maps it instead of showing `error`. */
  code?: string
  /** Set for world installs: the folders created inside `saves`. */
  worlds?: InstalledWorldInfo[]
}

export interface InstallModpackPayload {
  folderName: string
  mcVersion: string
  loader: string
  mrpackUrl: string
  /** `install` reserves a free folder; `update` keeps the existing one. */
  mode?: 'install' | 'update'
}

export interface ModpackIndexEntry {
  path?: string
  filename?: string
  downloads?: string[]
  [key: string]: unknown
}

export interface ModpackIndex {
  name?: string
  files?: ModpackIndexEntry[]
  [key: string]: unknown
}

export interface InstallModpackResult {
  success: boolean
  modCount?: number
  index?: ModpackIndex
  error?: string
  /** Stable failure code; the English UI maps it instead of showing `error`. */
  code?: string
  loaderInstalled?: boolean
  /** Loader kind and versions the .mrpack actually requires, not the UI label. */
  loader?: string
  mcVersion?: string
  /** Loader version the installer actually selected, for the instance profile. */
  loaderVersion?: string
  versionId?: string
  /** Actual folder on disk, unique when the requested one was already taken. */
  folderName?: string
  /** Relative paths of every override file the pack installed. */
  overrideFiles?: string[]
  /** Pack files that were skipped, as "name: reason". The rest installed. */
  warnings?: string[]
}

export interface ModpackInstallProgress {
  folderName: string
  percent: number
  label: string
}

export interface LaunchProgress {
  folderName: string
  profileName: string
  percent: number
  label: string
  /** Main-process start timestamp, so a remounted card resumes the curve. */
  startedAt?: number
}

export interface ContentFilePayload {
  folderName: string
  type: string
}

export interface ContentActionResult {
  success: boolean
  /** New name on disk; the row must follow `x.jar` ↔ `x.jar.disabled`. */
  fileName?: string
  error?: string
  code?: string
}

export interface HashContentFilesPayload {
  folderName: string
  files: Array<{ fileName: string; type: string }>
}

export type HashContentFilesResult = Record<string, string>

export interface IdentifiedContentFile {
  /** Empty when only the jar itself knows the file, not a store. */
  source: 'modrinth' | 'curseforge' | ''
  projectId: string
  slug?: string
  name: string
  iconUrl: string
  versionNumber: string
}

export type IdentifyContentFilesResult = Record<string, IdentifiedContentFile>

export interface UploadLocalModPayload {
  folderName: string
  filePath: string
  itemType: string
  /** Correlates installer progress with the footer task bar. */
  taskId?: string
}

export interface UploadLocalModResult {
  success: boolean
  error?: string
  fileName?: string
  destPath?: string
  itemType?: string
  /** Read from the JAR manifest so the list never has to show a bare file name. */
  modName?: string
  modVersion?: string
  modLoader?: string
  iconBase64?: string | null
  /** Set for world uploads: the folders created inside `saves`. */
  worlds?: InstalledWorldInfo[]
}

export interface ExportProfilePayload {
  format: 'mrpack' | 'zip'
  instanceName: string
  folderName: string
  manifest: unknown
  options: unknown
  savePath?: string
  suggestedFileName: string
  mrpackIndex?: unknown
}

export interface ExportProfileResult {
  success: boolean
  filePath?: string
  fileName?: string
  fileSize?: number
  error?: string
  /** Stable failure code; the English UI maps it instead of showing `error`. */
  code?: string
}

export interface ImportPreviewPayload {
  error?: string
  format?: "mrpack" | "curseforge" | "zip"
  title?: string
  minecraftVersion?: string
  modloader?: string
  modloaderVersion?: string
  description?: string
  author?: string
  fileSize?: number
  totalFiles?: number
  modCount?: number
  resourcepackCount?: number
  shaderCount?: number
  datapackCount?: number
  worldCount?: number
  hasIcon?: boolean
  hasBanner?: boolean
  hasConfig?: boolean
  hasScreenshots?: boolean
  worlds?: string[]
  isModpack?: boolean
}

export interface ImportProfilePayload {
  filePath: string
  taskId?: string
  targetInstanceName: string
  installMods: boolean
  installResourcepacks: boolean
  installShaderpacks: boolean
  installDatapacks: boolean
  installWorlds: boolean
  installConfig: boolean
  installScreenshots: boolean
}

export interface ImportProfileResult {
  success: boolean
  instanceId?: string
  instanceName?: string
  profile?: Record<string, unknown>
  error?: string
  /** Stable failure code; the English UI maps it instead of showing `error`. */
  code?: string
  modsInstalled?: number
  resourcepacksInstalled?: number
  shaderpacksInstalled?: number
  datapacksInstalled?: number
  worldsImported?: number
  /** True when the content was merged into an existing instance. */
  merged?: boolean
  /** Files left untouched because the target already had them. */
  existingFiles?: number
  /** Non-fatal problems reported after a successful import (e.g. skipped files). */
  warnings?: string[]
}

export interface ExternalInstanceCounts {
  mods: number
  resourcepacks: number
  shaderpacks: number
  datapacks: number
  worlds: number
  config: number
  screenshots: number
  files: number
  bytes: number
}

export interface ExternalInstancePreviewPayload {
  success: boolean
  source?: 'prism' | 'curseforge' | 'modrinth'
  sourceLabel?: string
  name?: string
  minecraftVersion?: string
  loader?: string | null
  loaderVersion?: string
  iconPath?: string | null
  gameDir?: string
  counts?: ExternalInstanceCounts
  error?: string
}

export interface ImportExternalPayload {
  directory: string
  targetInstanceName: string
  /** Add only missing content to an existing instance instead of creating one. */
  mergeIntoExisting?: boolean
  installMods: boolean
  installResourcepacks: boolean
  installShaderpacks: boolean
  installDatapacks: boolean
  installWorlds: boolean
  installConfig: boolean
  installScreenshots: boolean
}

export interface UpdateModpackPayload {
  folderName: string
  filePath: string
}

export interface UpdateModpackResult {
  success: boolean
  folderName?: string
  /** Version des neuen Packs, wie sie im Manifest steht. */
  version?: string
  mcVersion?: string
  loader?: string
  loaderVersion?: string
  added?: number
  updated?: number
  removed?: number
  kept?: number
  downloadedBytes?: number
  /** Inhaltsliste nach dem Update, mit Projekt-ID und Quelle aus dem Ledger. */
  content?: unknown[]
  mods?: number
  modpackSource?: 'modrinth' | 'curseforge'
  error?: string
  code?: string
}

export interface ScreenshotDeletePayload {
  absolutePath: string
  sourceAbsolutePath?: string
}

export interface ServerPingResult {
  online: boolean
  playersOnline: number
  playersMax: number
  motd: string
  ping: number
  version: string
  icon: string | null
  error?: string
}

export interface LaunchApi {
  start(payload: LaunchGamePayload): Promise<void>
  stop(payload: LaunchStopPayload): Promise<boolean>
  onStatus(callback: (status: string) => void): Unsubscribe
  onClosed(callback: (data: GameClosedPayload) => void): Unsubscribe
  onReady(callback: (profileName: string) => void): Unsubscribe
  onFailed(callback: (data: LaunchFailedPayload) => void): Unsubscribe
  onProgress(callback: (data: LaunchProgress) => void): Unsubscribe
}

export interface LogsApi {
  analyze(instanceId: string, launchId?: string): Promise<LogAnalysisResult>
  applyFix(analysisId: string, actionId: string): Promise<LogFixResult>
  undoFix(undoToken: string): Promise<LogFixResult>
  readLatest(folderName: string): Promise<string>
  createSupportBundle(destination: string): Promise<SupportBundleResult>
}

export interface SettingsApi {
  get(): Promise<SettingsSnapshot | null>
  save(settings: SettingsSnapshot): Promise<boolean>
  onFlushBeforeClose(callback: () => void): Unsubscribe
  flushBeforeCloseComplete(): void
}

/** Mirrors `electron/instances/worlds.ts`; each locomotion stat stays separate. */
export interface DistanceStats {
  walkCm: number
  sprintCm: number
  crouchCm: number
  swimCm: number
  flyCm: number
  climbCm: number
  fallCm: number
  walkOnWaterCm: number
  walkUnderWaterCm: number
  aviateCm: number
  minecartCm: number
  boatCm: number
  pigCm: number
  horseCm: number
  striderCm: number
  happyGhastCm: number
}

/** Mirrors `electron/statistics.ts`; one instance's slice of the aggregate. */
export interface StatisticsInstanceSummary {
  id: string
  name: string
  version: string
  loader: string
  playTimeMs: number
  sessions: number
  worlds: number
  distance: DistanceStats
  blocksMined: number
  blocksPlaced: number
  mobsKilled: number
  deaths: number
  jumps: number
}

/** Mirrors `electron/statistics.ts`; aggregated once in the main process. */
export interface StatisticsSummary {
  enabled: boolean
  playTimeMs: number
  sessions: number
  firstPlayedAt: number
  lastPlayedAt: number
  distance: DistanceStats
  blocksMined: number
  blocksPlaced: number
  mobsKilled: number
  deaths: number
  jumps: number
  instances: number
  worlds: number
  perInstance: StatisticsInstanceSummary[]
  generatedAt: number
}

export interface StatisticsApi {
  summary(): Promise<StatisticsSummary | undefined>
}

export type WorldGamemode = 'survival' | 'creative' | 'adventure' | 'spectator'

/** Mirrors `electron/instances/worlds.ts`; worlds are detected from `saves` on disk. */
export interface WorldSummary {
  folderName: string
  name: string
  gamemode: WorldGamemode | null
  hardcore: boolean
  version: string | null
  lastPlayed: number | null
  playtimeMs: number | null
  playtimeSource: 'stats' | 'world-age' | 'none'
  playtimeApproximate: boolean
  playerCount: number
  iconDataUrl: string | null
  error?: string
}

export interface InstanceBackup {
  id: string
  createdAt: number
  reason: string
  files: number
  bytes: number
}

export interface BackupListResult {
  success: boolean
  backups?: InstanceBackup[]
  path?: string
  error?: string
  code?: string
}

export interface BackupActionResult {
  success: boolean
  backup?: InstanceBackup | null
  empty?: boolean
  files?: number
  bytes?: number
  error?: string
  code?: string
  /** Was trotz Erfolg liegen blieb, etwa Reste einer misslungenen Rotation. */
  warnings?: string[]
}

export interface WorldActionResult {
  success: boolean
  worldName?: string
  path?: string
  files?: number
  bytes?: number
  error?: string
  code?: string
  /** Was trotz Erfolg liegen blieb, etwa nicht löschbare Reste. */
  warnings?: string[]
}

export interface CloneInstanceResult {
  success: boolean
  profile?: InstanceProfileRecord
  error?: string
  code?: string
}

export interface CreateShortcutResult {
  success: boolean
  path?: string
  error?: string
  code?: string
}

export interface BackgroundTaskProgress {
  id: string
  percent: number | null
  label: string
}

export interface PreflightIssue {
  /** Stable id of the finding, e.g. `duplicate-mod`. */
  kind: string
  severity: 'error' | 'warning'
  title: string
  detail: string
  /** Files the "Disable" action would rename to `*.disabled`. */
  disable: string[]
}

export interface PreflightResult {
  success: boolean
  checkedMods?: number
  issues?: PreflightIssue[]
  /** Set when the instance has no installed version to check against. */
  skipped?: string
  error?: string
}

export interface PreflightDisableResult {
  success: boolean
  disabled?: string[]
  failed?: string[]
  error?: string
}

export interface DoctorFinding {
  code: string
  severity: 'error' | 'warning' | 'info'
  title: string
  detail: string
  /** `resource-packs` can be fixed by the launcher itself. */
  action?: string
}

export interface DoctorReport {
  instance: string
  versionId: string
  minecraftVersion: string | null
  fabric: boolean
  findings: DoctorFinding[]
  error?: string
}

/** Where the cosmetic packages actually reach the game, per instance. */
export interface CosmeticInstanceStatus {
  folderName: string | null
  name: string
  versionId: string
  minecraftVersion: string | null
  fabric: boolean
  excluded: boolean
  supported: boolean
  modBundled: boolean
  modForeign: boolean
  fabricApi: boolean
}

export interface InstancesApi {
  list(): Promise<CoreInstanceRecord[]>
  /** Actual size on disk; computed when an instance is opened. */
  diskUsage(folderName: string): Promise<{ success: boolean; bytes: number; label: string } | undefined>
  /** Reads the instance's mod jars before starting; never blocks the launch. */
  preflight(folderName: string): Promise<PreflightResult | undefined>
  preflightDisable(folderName: string, files: string[]): Promise<PreflightDisableResult | undefined>
  create(data: CreateInstancePayload): Promise<CreateInstanceResult>
  rename(data: { oldFolderName: string; newName: string }): Promise<RenameInstanceResult>
  clone(data: { folderName: string; newName?: string }): Promise<CloneInstanceResult>
  createShortcut(data: { folderName: string; instanceName: string }): Promise<CreateShortcutResult>
  deleteFiles(folderName: string): Promise<{ success: boolean; deleted?: boolean; screenshots?: number; error?: string; code?: string }>
  openFolder(folderName: string): Promise<void>
  openProfileFolder(name: string): Promise<void>
  listWorlds(folderName: string): Promise<WorldSummary[]>
  openWorld(folderName: string, worldName: string): Promise<WorldActionResult>
  exportWorld(data: { folderName: string; worldName: string; savePath?: string }): Promise<WorldActionResult>
  importWorld(data: { folderName: string; filePath: string }): Promise<WorldActionResult>
  deleteWorld(data: { folderName: string; worldName: string }): Promise<WorldActionResult>
  listBackups(folderName: string): Promise<BackupListResult>
  createBackup(data: { folderName: string; reason?: string }): Promise<BackupActionResult>
  restoreBackup(data: { folderName: string; backupId: string }): Promise<BackupActionResult>
  deleteBackup(data: { folderName: string; backupId: string }): Promise<BackupActionResult>
  openBackupsFolder(folderName: string): Promise<{ success: boolean; path?: string; error?: string }>
  repair(data: RepairProfilePayload): Promise<{ success: boolean; error?: string; code?: string }>
  changeVersion(data: ChangeInstanceVersionPayload): Promise<ChangeInstanceVersionResult>
  /** Text report of everything that keeps installed content from loading. */
  doctor(folderName: string): Promise<DoctorReport | undefined>
  doctorFix(data: { folderName: string; action: string }): Promise<DoctorReport | undefined>
  setResourcePack(data: { folderName: string; fileName: string; enabled: boolean }): Promise<{
    success: boolean
    changed?: boolean
    selected?: string[]
    error?: string
  } | undefined>
  updateLaunchSettings(
    folderName: string,
    patch: InstanceLaunchSettingsPatch,
  ): Promise<InstanceFileRecord>
  getProfiles(): Promise<InstanceProfileRecord[] | null>
  saveProfiles(profiles: InstanceProfileRecord[]): Promise<boolean>
  onLaunchRequest(callback: (folderName: string) => void): Unsubscribe
  onInstallProgress(callback: (data: InstanceInstallProgress) => void): Unsubscribe
}


export interface InstanceModUpdate {
  file: string
  projectId: string
  versionId: string
  versionNumber: string
  fileName: string
  url: string
  loaders: string[]
  gameVersions: string[]
}

export interface InstanceModUpdateResult {
  resolved: string[]
  updates: InstanceModUpdate[]
}

export interface ModsApi {
  checkUpdates(data: { folderName: string }): Promise<InstanceModUpdateResult>
  curseforgeSearch(data: {
    query: string
    sortBy: string
    modFilter?: string
    gameVersion?: string
    modLoaderType?: number
    index?: number
    pageSize?: number
  }): Promise<CurseForgeSearchReply | undefined>
  curseforgeProject(modId: string | number): Promise<CurseForgeProjectResult | undefined>
  curseforgeFiles(
    modId: string | number,
    gameVersion?: string,
    modLoaderType?: number,
  ): Promise<CurseForgeFilesResult | undefined>
  download(data: DownloadModPayload): Promise<DownloadModResult>
  installModpack(data: InstallModpackPayload): Promise<InstallModpackResult>
  uploadLocal(data: UploadLocalModPayload): Promise<UploadLocalModResult>
  listContentFiles(data: ContentFilePayload): Promise<string[]>
  identifyContentFiles(data: HashContentFilesPayload): Promise<IdentifyContentFilesResult>
  deleteContentFile(data: ContentFilePayload & { fileName: string }): Promise<boolean>
  /** Renames `x.jar` to `x.jar.disabled` (or back) so the game obeys the switch. */
  setContentEnabled(data: ContentFilePayload & {
    fileName: string
    enabled: boolean
  }): Promise<ContentActionResult | undefined>
  onModpackProgress(callback: (data: ModpackInstallProgress) => void): Unsubscribe
}

export interface DialogsApi {
  open(options?: DialogOpenOptions): Promise<DialogOpenResult>
  save(options?: DialogSaveOptions): Promise<DialogSaveResult>
  showItem(filePath: string): Promise<void>
  readImage(filePath: string): Promise<string | null>
}

export interface ProfilesApi {
  export(data: ExportProfilePayload): Promise<ExportProfileResult>
  importPreview(filePath: string): Promise<ImportPreviewPayload | null>
  import(data: ImportProfilePayload): Promise<ImportProfileResult>
  externalPreview(directory: string): Promise<ExternalInstancePreviewPayload | null>
  importExternal(data: ImportExternalPayload): Promise<ImportProfileResult>
  updateModpack(data: UpdateModpackPayload): Promise<UpdateModpackResult>
}

export interface AccountView {
  id: string
  name: string
  uuid: string
  type: string
  active: boolean
  avatar?: string
  hasToken: boolean
}

export interface AccountsApi {
  list(): Promise<AccountView[] | undefined>
  setActive(id: string): Promise<AccountView[] | undefined>
  remove(id: string): Promise<AccountView[] | undefined>
}

export interface AuthApi {
  status(): Promise<MicrosoftAuthStatus | undefined>
  login(): Promise<MicrosoftAuthStatus | undefined>
  cancel(): Promise<boolean | undefined>
  refresh(accountId?: string): Promise<MicrosoftAuthStatus | undefined>
  signOut(accountId?: string): Promise<MicrosoftAuthStatus | undefined>
  identity(): Promise<{ uuid: string | null; username: string | null; type: string } | null>
  onStatus(callback: (status: MicrosoftAuthStatus) => void): Unsubscribe
}

export interface WindowApi {
  minimize(): void
  maximize(): void
  isMaximized(): Promise<boolean>
  onMaximizedChange(callback: (maximized: boolean) => void): () => void
  focus(): void
  close(): void
}

export interface JavaApi {
  versions(forceRescan?: boolean): Promise<JavaVersion[] | null>
}

export interface LoadersApi {
  forgeVersions(): Promise<string[] | null>
  neoforgeVersions(): Promise<string[] | null>
}

export interface VersionsApi {
  /** Core's cached Mojang manifest, `null` when it has neither network nor cache. */
  manifest(): Promise<Array<{ id: string; type: string; releaseTime: string }> | null>
}

export interface ServersDatInstance {
  folderName: string
  written?: number
  kept?: number
  error?: string
}

export interface ServersDatSyncResult {
  success: boolean
  written: number
  kept: number
  instances: ServersDatInstance[]
  skipped: string[]
  error?: string | null
}

export interface ServersApi {
  ping(serverIp: string): Promise<ServerPingResult>
  /** Writes the launcher list into every instance's `servers.dat`. */
  syncDat(data: { servers: { name: string; ip: string }[]; folderName?: string }): Promise<ServersDatSyncResult>
}

export interface ScreenshotsApi {
  collect(): Promise<ScreenshotItem[]>
  delete(payload: ScreenshotDeletePayload): Promise<boolean>
  openFolder(): Promise<void>
}

export interface SystemApi {
  copy(text: string): void
  openExternal(url: string): void
  /** Tells the core the UI is rendered; only then a shortcut launch starts. */
  ready(): void
}

export interface TasksApi {
  onProgress(callback: (data: BackgroundTaskProgress) => void): Unsubscribe
}

export type UpdateState =
  | 'disabled'
  | 'idle'
  | 'checking'
  | 'available'
  | 'downloading'
  | 'downloaded'
  | 'installing'
  | 'not-available'
  | 'error'

export interface UpdateStatus {
  state: UpdateState
  currentVersion: string
  version?: string
  percent?: number
  message?: string
  checkedAt?: number
}

export interface UpdatesApi {
  state(): Promise<UpdateStatus | undefined>
  check(): Promise<UpdateStatus | undefined>
  install(): Promise<boolean | undefined>
  onStatus?(callback: (status: UpdateStatus) => void): Unsubscribe
}

export type SkinVariant = 'classic' | 'slim'

export interface VanillaCapeSnapshot {
  id: string
  name: string
  url: string
  active: boolean
}

export interface SkinSnapshot {
  account: { id: string; name: string; uuid: string; online: boolean } | null
  /** Capes Mojang already owns for the account; display only. */
  capes: VanillaCapeSnapshot[]
  skin: {
    url: string | null
    source: 'local' | 'profile' | 'none'
    variant: SkinVariant
    updatedAt?: number
    applied: boolean
  }
  canApplySkin: boolean
}

/** Locally cached skin PNG for the start page, as a data URL. */
export interface SkinAvatar {
  url: string | null
  updatedAt: number
}

export interface SkinAvatarRequest {
  uuid?: string | null
  name?: string | null
}

export interface SkinsApi {
  snapshot(): Promise<SkinSnapshot | undefined>
  saveSkin(payload: { bytes: Uint8Array; variant: SkinVariant }): Promise<SkinSnapshot | undefined>
  setSkinVariant(variant: SkinVariant): Promise<SkinSnapshot | undefined>
  resetSkin(): Promise<SkinSnapshot | undefined>
  applySkin(): Promise<SkinSnapshot | undefined>
  /** Sets the active Mojang cape, or hides it with null. */
  selectCape(capeId: string | null): Promise<SkinSnapshot | undefined>
  refresh(): Promise<SkinSnapshot | undefined>
  /** Cached avatar from disk only; no network, resolves in milliseconds. */
  avatar(data: SkinAvatarRequest): Promise<SkinAvatar | undefined>
  /** Reloads the avatar in the background and updates the cache. */
  refreshAvatar(data: SkinAvatarRequest): Promise<SkinAvatar | undefined>
}

export type CosmeticSlot = "head" | "back" | "cape"

export interface CosmeticPreviewPart {
  /** PNG data URL from the package itself. */
  texture: string
  textureWidth: number
  textureHeight: number
  cubes: BedrockCube[]
}

export interface CosmeticPreview {
  id: string
  name: string
  creator: string
  description: string
  rarity: string
  slots: CosmeticSlot[]
  faces: number
  parts: CosmeticPreviewPart[]
}

export interface InstalledCosmetic {
  file: string
  name: string
  creator: string
  description: string
  rarity: string
  slots: CosmeticSlot[]
  bytes: number
  valid: boolean
  error?: string
}

export interface ShopItem {
  id: string
  name: string
  creator: string
  description: string
  rarity: string
  slots: CosmeticSlot[]
  file: string
  /** Preview image: data URL from the bundle, https URL from GitHub. */
  image: string | null
  remote: boolean
}

export interface ShopCatalog {
  items: ShopItem[]
  source: "remote" | "cache" | "local"
  /** Which host served the live catalog. */
  via?: "github" | "cdn"
  error?: string
}

export interface CosmeticMirrorReport {
  added: number
  updated: number
  removed: number
  kept: number
  failed: number
}

export interface CosmeticInstallResult {
  items: InstalledCosmetic[]
  mirror: CosmeticMirrorReport
}

export interface CosmeticsApi {
  /** Account-wide library, mirrored into every instance. */
  list(): Promise<InstalledCosmetic[] | undefined>
  preview(payload: { file: string }): Promise<CosmeticPreview | undefined>
  remove(payload: { file: string }): Promise<InstalledCosmetic[] | undefined>
  shop(): Promise<ShopCatalog | undefined>
  shopPreview(id: string): Promise<CosmeticPreview | undefined>
  install(payload: { id: string }): Promise<CosmeticInstallResult | undefined>
  instances(): Promise<CosmeticInstanceStatus[] | undefined>
}

export interface BambooApi {
  icons: {
    /** Decoded by the main process on first use; null for an unknown name. */
    get(name: string): Promise<string | null>
  }
  launch: LaunchApi
  logs: LogsApi
  settings: SettingsApi
  statistics: StatisticsApi
  instances: InstancesApi
  mods: ModsApi
  dialogs: DialogsApi
  profiles: ProfilesApi
  tasks: TasksApi
  auth: AuthApi
  accounts: AccountsApi
  skins: SkinsApi
  cosmetics: CosmeticsApi
  window: WindowApi
  java: JavaApi
  loaders: LoadersApi
  versions: VersionsApi
  servers: ServersApi
  screenshots: ScreenshotsApi
  updates: UpdatesApi
  system: SystemApi
}

declare global {
  // The renderer only ever sees metadata; tokens stay in the OS secret store.
  interface MicrosoftAccountStatus {
    id: string
    name: string
    uuid: string
    type: string
    active: boolean
    avatar: string
    expiresAt?: number
    expired: boolean
    hasRefreshToken: boolean
  }

  interface MicrosoftAuthStatus {
    signedIn: boolean
    pending: boolean
    tokenStoreDegraded: boolean
    /** Nur beim Abmelden: Die Sitzung blieb trotz Fehler gespeichert. */
    error?: string
    account: MicrosoftAccountStatus | null
  }

  interface ScreenshotItem {
    id: string;
    title: string;
    fileName: string;
    source: string;
    instance: string;
    world: string | null;
    date: number;
    sizeBytes: number;
    sizeStr: string;
    dimensions: string;
    url: string;
    absolutePath: string;
    sourceAbsolutePath: string;
  }
  interface Window {
    electronAPI?: BambooApi
  }
}
