import React, { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import type { Dispatch, SetStateAction } from 'react'
import {
  Backpack,
  Check,
  ChevronDown,
  Crown,
  Download,
  Flag,
  Info,
  Loader2,
  Package,
  RefreshCw,
  Store,
  Trash2,
} from 'lucide-react'
import type {
  CosmeticInstanceStatus,
  CosmeticPreview,
  CosmeticSlot,
  InstalledCosmetic,
  ShopCatalog,
  ShopItem,
  SkinSnapshot,
} from '../../electron'
import type { LanguageType } from '../../lib/translations'
import type { LauncherPreferences } from '../../lib/launcherPreferences'
import { Dialog } from '../Dialog'
import { dialogButton } from '../dialogSupport'
import { Toggle } from '../settings/SettingsPrimitives'
import { useToast } from '../Toast'
import { CosmeticStage } from './CosmeticStage'
import { DEFAULT_SKIN_URL } from './cosmeticViewer'

interface CosmeticsTabProps {
  snapshot: SkinSnapshot | null
  lang: LanguageType
  /** Reloads the page-level skin snapshot; the tab only owns the package lists. */
  onRefresh?: () => Promise<void>
  /** Instances that can receive the packages; folder names identify them. */
  instances?: Array<{ folderName?: string; name: string }>
  preferences: LauncherPreferences
  setPreferences: Dispatch<SetStateAction<LauncherPreferences>>
}

type Selection = { kind: 'installed'; file: string } | { kind: 'shop'; id: string }

const PRIMARY =
  'inline-flex h-9 items-center justify-center gap-2 rounded-[8px] bg-ink px-3 text-small font-medium text-root transition-colors duration-[var(--t-quick)] ease-[var(--ease-out)] hover:bg-ink/90 disabled:cursor-not-allowed disabled:opacity-35 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40'
const QUIET =
  'inline-flex h-8 items-center justify-center gap-1.5 rounded-[8px] px-2 text-micro font-medium text-ink-tertiary transition-colors duration-[var(--t-quick)] ease-[var(--ease-out)] hover:bg-hover hover:text-ink disabled:cursor-not-allowed disabled:opacity-35 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40'
const PANEL = 'rounded-[16px] border border-hairline bg-surface'

const RARITY_COLOR: Record<string, string> = {
  Common: '#9BAAA1',
  Uncommon: '#7FD9A0',
  Rare: '#7EC2E8',
  Epic: '#E8A56A',
  Legendary: '#E6C15C',
}

const SLOT_ICON: Record<CosmeticSlot, React.ComponentType<{ className?: string }>> = {
  head: Crown,
  back: Backpack,
  cape: Flag,
}

function slotOf(slots: CosmeticSlot[]): CosmeticSlot {
  if (slots.includes('head')) return 'head'
  if (slots.includes('cape')) return 'cape'
  return 'back'
}

function slotLabel(slots: CosmeticSlot[], de: boolean): string {
  const slot = slotOf(slots)
  if (slot === 'head') return de ? 'Kopf' : 'Head'
  if (slot === 'cape') return 'Cape'
  return de ? 'Rücken' : 'Back'
}

/** Rarity already means something, so it keeps its colour - one dot, never a badge. */
const Rarity: React.FC<{ rarity: string }> = ({ rarity }) => (
  <span className="inline-flex shrink-0 items-center gap-1.5 text-micro text-ink-tertiary">
    <span
      className="h-1.5 w-1.5 shrink-0 rounded-full"
      style={{ backgroundColor: RARITY_COLOR[rarity] ?? RARITY_COLOR.Common }}
      aria-hidden
    />
    {rarity}
  </span>
)

const SlotTile: React.FC<{ slots: CosmeticSlot[]; active?: boolean; className?: string }> = ({
  slots,
  active,
  className = 'h-9 w-9',
}) => {
  const Icon = SLOT_ICON[slotOf(slots)]
  return (
    <span
      className={`flex shrink-0 items-center justify-center rounded-[6px] border ${className} ${
        active ? 'border-accent/40 bg-accent/[0.08]' : 'border-hairline bg-root/40'
      }`}
    >
      <Icon className={`h-4 w-4 ${active ? 'text-accent' : 'text-ink-quaternary'}`} />
    </span>
  )
}

/** Package artwork: the portrait plate is the product's real material, so it carries the list. */
const Artwork: React.FC<{
  image: string | null
  slots: CosmeticSlot[]
  active?: boolean
  className?: string
}> = ({ image, slots, active, className = 'h-[68px] w-[42px]' }) =>
  image ? (
    <span
      className={`shrink-0 overflow-hidden rounded-[6px] border ${
        active ? 'border-accent/40' : 'border-hairline'
      } ${className}`}
    >
      <img
        src={image}
        alt=""
        loading="lazy"
        className="h-full w-full object-cover"
        draggable={false}
      />
    </span>
  ) : (
    <SlotTile slots={slots} active={active} className={`${className} rounded-[6px]`} />
  )

export const CosmeticsTab: React.FC<CosmeticsTabProps> = ({
  snapshot,
  lang,
  onRefresh,
  instances = [],
  preferences,
  setPreferences,
}) => {
  const de = lang === 'de'
  const api = window.electronAPI?.cosmetics
  const deleteTitleId = useId()
  const instancesPanelId = useId()
  const { addToast } = useToast()
  const [mode, setMode] = useState<'installed' | 'shop'>('installed')
  const [installed, setInstalled] = useState<InstalledCosmetic[]>([])
  const [shop, setShop] = useState<ShopCatalog | null>(null)
  const [shopError, setShopError] = useState<string | null>(null)
  const [shopRefreshing, setShopRefreshing] = useState(false)
  const shopInFlight = useRef(false)
  const lastShopTry = useRef(0)
  const [selection, setSelection] = useState<Selection | null>(null)
  const [previewState, setPreviewState] = useState<{
    key: string
    preview: CosmeticPreview | null
    error: string | null
  } | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [deleteTarget, setDeleteTarget] = useState<InstalledCosmetic | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [showInstances, setShowInstances] = useState(false)
  const [instanceStatus, setInstanceStatus] = useState<CosmeticInstanceStatus[]>([])

  const selectionKey = selection
    ? selection.kind === 'installed'
      ? `installed:${selection.file}`
      : `shop:${selection.id}`
    : ''
  const preview = previewState?.key === selectionKey ? previewState.preview : null
  const previewError = previewState?.key === selectionKey ? previewState.error : null
  const shopLoading = mode === 'shop' && !shop && !shopError

  const applyList = useCallback((list: InstalledCosmetic[]) => {
    setInstalled(list)
    setSelection((current) =>
      current?.kind === 'installed' && list.some((entry) => entry.file === current.file)
        ? current
        : list[0]
          ? { kind: 'installed', file: list[0].file }
          : null,
    )
  }, [])

  useEffect(() => {
    if (!api) return
    let cancelled = false
    api
      .list()
      .then((list) => {
        if (!cancelled) applyList(list ?? [])
      })
      .catch((cause) => {
        if (!cancelled) setError(cause instanceof Error ? cause.message : String(cause))
      })
    return () => {
      cancelled = true
    }
  }, [api, applyList])

  const loadShop = useCallback(
    async (showSpinner = false) => {
      if (!api || shopInFlight.current) return
      shopInFlight.current = true
      lastShopTry.current = Date.now()
      if (showSpinner) setShopRefreshing(true)
      try {
        const catalog = await api.shop()
        setShop(catalog ?? { items: [], source: 'local' })
        setShopError(null)
      } catch (cause) {
        setShopError(cause instanceof Error ? cause.message : String(cause))
      } finally {
        shopInFlight.current = false
        if (showSpinner) setShopRefreshing(false)
      }
    },
    [api],
  )

  // Loaded up front: the shop artwork is also what makes the library scannable.
  useEffect(() => {
    void loadShop()
  }, [loadShop])

  // Ohne diese Sicht ist nicht zu erkennen, ob die Pakete im Spiel ankommen:
  // Bibliothek und Instanzordner sagen nichts über die Mod.
  useEffect(() => {
    if (!api || instances.length === 0) return
    let cancelled = false
    api
      .instances()
      .then((rows) => {
        if (!cancelled) setInstanceStatus(rows ?? [])
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [api, instances.length, showInstances])

  useEffect(() => {
    if (!api || !selection) return
    let cancelled = false
    const key = selectionKey
    const request =
      selection.kind === 'installed'
        ? api.preview({ file: selection.file })
        : api.shopPreview(selection.id)
    request
      .then((result) => {
        if (!cancelled) setPreviewState({ key, preview: result ?? null, error: null })
      })
      .catch((cause) => {
        if (!cancelled) {
          setPreviewState({
            key,
            preview: null,
            error: cause instanceof Error ? cause.message : String(cause),
          })
        }
      })
    return () => {
      cancelled = true
    }
  }, [api, selection, selectionKey])

  const installedItem =
    selection?.kind === 'installed'
      ? installed.find((entry) => entry.file === selection.file) ?? null
      : null
  const shopItem =
    selection?.kind === 'shop' ? shop?.items.find((entry) => entry.id === selection.id) ?? null : null
  const activeName = installedItem?.name ?? shopItem?.name ?? null
  const activeRarity = installedItem?.rarity ?? shopItem?.rarity ?? 'Common'
  const activeSlots = installedItem?.slots ?? shopItem?.slots ?? (['back'] as CosmeticSlot[])
  const activeCreator = installedItem?.creator ?? shopItem?.creator ?? ''
  const activeDescription = installedItem?.description ?? shopItem?.description ?? ''
  const activeBytes = installedItem?.bytes ?? null

  const imageByName = useMemo(() => {
    const map = new Map<string, string>()
    for (const item of shop?.items ?? []) {
      if (item.image) map.set(item.name.toLowerCase(), item.image)
    }
    return map
  }, [shop])
  const installedNames = useMemo(
    () => new Set(installed.map((entry) => entry.name.toLowerCase())),
    [installed],
  )

  // The list stores folder names: a renamed instance keeps its exclusion.
  const instanceKeyOf = (instance: { folderName?: string; name: string }) =>
    instance.folderName?.trim() || instance.name.trim()
  const excludedKeys = useMemo(
    () => new Set((preferences.cosmetics?.excludedInstances ?? []).map((name) => name.toLowerCase())),
    [preferences.cosmetics?.excludedInstances],
  )
  const excludedCount = instances.filter((instance) =>
    excludedKeys.has(instanceKeyOf(instance).toLowerCase()),
  ).length
  const instanceSummary =
    excludedCount === 0
      ? de
        ? instances.length === 1
          ? 'Die Instanz bekommt die Pakete'
          : `Alle ${instances.length} Instanzen`
        : instances.length === 1
          ? 'The instance gets the packages'
          : `All ${instances.length} instances`
      : de
        ? `${excludedCount} von ${instances.length} ausgeschlossen`
        : `${excludedCount} of ${instances.length} excluded`

  const statusFor = (key: string) => {
    const wanted = key.toLowerCase()
    return (
      instanceStatus.find((status) =>
        [status.folderName, status.name]
          .filter((value): value is string => typeof value === 'string' && value.length > 0)
          .some((value) => value.toLowerCase() === wanted),
      ) ?? null
    )
  }

  const statusText = (key: string): string | null => {
    const status = statusFor(key)
    if (!status) return null
    if (status.excluded) return de ? 'Ausgeschlossen: bekommt keine Pakete' : 'Excluded: receives no packages'
    if (!status.supported) return de ? 'Cosmetics laufen nur auf 26.3 · Fabric' : 'Cosmetics run on 26.3 · Fabric only'
    if (status.modForeign) return de ? 'Eigene Cosmiq-Version aktiv' : 'Your own Cosmiq build is active'
    if (status.modBundled) return de ? 'Mod aktiv, Pakete kommen im Spiel an' : 'Mod active, packages reach the game'
    if (!status.fabricApi) return de ? 'Fabric API fehlt: Mod wird nicht eingesetzt' : 'Fabric API missing: mod not installed'
    return de ? 'Mod wird beim nächsten Start eingesetzt' : 'Mod is installed on the next start'
  }

  const setInstanceIncluded = (key: string, included: boolean) => {
    setPreferences((prev) => {
      const current = prev.cosmetics?.excludedInstances ?? []
      const rest = current.filter((name) => name.toLowerCase() !== key.toLowerCase())
      return {
        ...prev,
        cosmetics: { ...prev.cosmetics, excludedInstances: included ? rest : [...rest, key] },
      }
    })
  }

  const includeAllInstances = () => {
    setPreferences((prev) => ({ ...prev, cosmetics: { ...prev.cosmetics, excludedInstances: [] } }))
  }

  const install = async (item: ShopItem) => {
    if (!api || busy) return
    setBusy(`install:${item.id}`)
    setError(null)
    try {
      const result = await api.install({ id: item.id })
      const next = result?.items ?? []
      setInstalled(next)
      const file = next.find((entry) => entry.name.toLowerCase() === item.name.toLowerCase())?.file
      const wasInstalled = installedNames.has(item.name.toLowerCase())
      addToast({
        type: 'success',
        message: de
          ? `${item.name} ${wasInstalled ? 'aktualisiert' : 'installiert'}.`
          : `${item.name} ${wasInstalled ? 'updated' : 'installed'}.`,
      })
      if (result?.mirror.failed) {
        addToast({
          type: 'error',
          message: de
            ? `${result.mirror.failed} Kopie(n) in Instanzen konnten nicht ersetzt werden. Schließe das Spiel und installiere erneut.`
            : `${result.mirror.failed} instance ${result.mirror.failed === 1 ? 'copy' : 'copies'} could not be replaced. Close the game and install again.`,
        })
      } else if (result?.mirror.kept) {
        addToast({
          type: 'error',
          message: de
            ? `${result.mirror.kept} selbst geänderte Kopie(n) bleiben erhalten.`
            : `${result.mirror.kept} hand-edited ${result.mirror.kept === 1 ? 'copy stays' : 'copies stay'} unchanged.`,
        })
      }
      if (file) setSelection({ kind: 'installed', file })
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(null)
    }
  }

  const confirmDelete = async () => {
    if (!api || !deleteTarget) return
    setBusy(`remove:${deleteTarget.file}`)
    setError(null)
    try {
      const list = await api.remove({ file: deleteTarget.file })
      applyList(list ?? [])
      addToast({
        type: 'success',
        message: de ? `${deleteTarget.name} gelöscht.` : `${deleteTarget.name} deleted.`,
      })
      setDeleteTarget(null)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(null)
    }
  }

  const refresh = async () => {
    if (!api) return
    setBusy('refresh')
    setError(null)
    try {
      await onRefresh?.()
      applyList((await api.list()) ?? [])
      await loadShop()
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(null)
    }
  }

  // Ein alter Katalog darf nicht für immer stehen bleiben: beim Öffnen des
  // Shops wird nachgeladen, wenn der letzte Versuch eine Weile her ist.
  const openShop = () => {
    setMode('shop')
    if (!api || busy || shopInFlight.current) return
    // Auch ein erfolgreicher Katalog wird irgendwann alt: nach einer Minute
    // wird beim Öffnen erneut geladen, damit neue Pakete ohne Neustart da sind.
    // Nach einem Fehlschlag darf der nächste Versuch deutlich früher kommen.
    const cooldown = shop?.error || shopError ? 5_000 : 60_000
    if (Date.now() - lastShopTry.current < cooldown) return
    void loadShop(true)
  }

  const shopProblem = shop?.error ?? shopError

  if (!api) {
    return (
      <p className={`m-0 mt-6 px-5 py-6 text-mini text-ink-tertiary ${PANEL}`}>
        {de ? 'Die Cosmetic-Brücke ist nicht verfügbar.' : 'The cosmetic bridge is not available.'}
      </p>
    )
  }

  // A back or cape cosmetic replaces the vanilla cape; showing both overlaps.
  const cosmeticCoversBack = !!preview && preview.slots.some((slot) => slot !== 'head')
  const vanillaCape =
    !cosmeticCoversBack ? (snapshot?.capes.find((cape) => cape.active)?.url ?? null) : null
  const focusView = preview?.slots.includes('head') ? 'front' : 'back'

  return (
    <>
      <div className="mt-6 grid items-start gap-6 lg:grid-cols-[360px_minmax(0,1fr)]">
        {/* The wardrobe mirror: the one place this tab gets material and light. */}
        <aside className="min-w-0 lg:sticky lg:top-6">
          <section className={PANEL} data-tour="cosmetics-stage">
            <div className="overflow-hidden rounded-t-[16px]">
              <CosmeticStage
                skinUrl={snapshot?.skin.url ?? DEFAULT_SKIN_URL}
                variant={snapshot?.skin.variant ?? 'classic'}
                preview={preview}
                capeUrl={vanillaCape}
                focusView={focusView}
                lang={lang}
              />
            </div>

            <div className="p-4">
              {selection ? (
                <>
                  <div className="flex items-baseline justify-between gap-3">
                    <h2 className="m-0 min-w-0 truncate text-title3 font-medium text-ink">
                      {activeName ?? (de ? 'Wird geladen' : 'Loading')}
                    </h2>
                    <Rarity rarity={activeRarity} />
                  </div>
                  <p className="m-0 mt-1 truncate text-micro text-ink-quaternary">
                    {[activeCreator, slotLabel(activeSlots, de)]
                      .concat(activeBytes ? `${(activeBytes / 1024).toFixed(0)} KB` : [])
                      .filter(Boolean)
                      .join(' · ')}
                  </p>
                  {previewError ? (
                    <p className="m-0 mt-3 text-micro leading-5 text-danger">{previewError}</p>
                  ) : activeDescription ? (
                    <p className="m-0 mt-3 line-clamp-3 text-mini leading-5 text-ink-secondary">
                      {activeDescription}
                    </p>
                  ) : null}

                  {installedItem ? (
                    <div className="mt-4 border-t border-hairline pt-3">
                      <button
                        type="button"
                        className="inline-flex h-7 items-center gap-1.5 rounded-[6px] px-2 text-micro font-medium text-ink-tertiary transition-colors duration-[var(--t-quick)] hover:bg-danger/10 hover:text-danger focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-danger/40 disabled:opacity-35"
                        onClick={() => setDeleteTarget(installedItem)}
                        disabled={busy !== null}
                      >
                        <Trash2 className="h-3.5 w-3.5" aria-hidden />
                        {de ? 'Löschen' : 'Delete'}
                      </button>
                    </div>
                  ) : shopItem ? (
                    <div className="mt-4 border-t border-hairline pt-3">
                      <button
                        type="button"
                        className={`${PRIMARY} w-full`}
                        onClick={() => void install(shopItem)}
                        disabled={busy !== null}
                      >
                        {busy === `install:${shopItem.id}` ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden />
                        ) : (
                          <Download className="h-3.5 w-3.5" aria-hidden />
                        )}
                        {installedNames.has(shopItem.name.toLowerCase())
                          ? de
                            ? 'Aktualisieren'
                            : 'Update'
                          : de
                            ? 'Installieren'
                            : 'Install'}
                      </button>
                    </div>
                  ) : null}
                </>
              ) : (
                <p className="m-0 text-mini leading-5 text-ink-tertiary">
                  {de
                    ? 'Wähle ein Cosmetic. Die Vorschau zeigt es an deinem Skin.'
                    : 'Pick a cosmetic. The preview shows it on your skin.'}
                </p>
              )}
            </div>
          </section>

          <div className="mt-3 flex items-start gap-2.5 rounded-[var(--r-lg)] border border-accent/30 bg-accent/[0.07] px-3.5 py-3">
            <Info className="mt-0.5 h-4 w-4 shrink-0 text-accent" aria-hidden />
            <div className="min-w-0">
              <p className="m-0 text-small font-medium text-ink">Minecraft 26.3 · Fabric</p>
              <p className="m-0 mt-0.5 text-mini leading-5 text-ink-secondary">
                {de
                  ? 'Cosmetics laufen nur in dieser Version. Einmal installiert, gelten sie in allen eingeschlossenen Instanzen.'
                  : 'Cosmetics run on this version only. Installed once, they apply to every included instance.'}
              </p>
            </div>
          </div>

          {instances.length > 0 ? (
            <section className={`${PANEL} mt-3 overflow-hidden`}>
              <button
                type="button"
                onClick={() => setShowInstances((open) => !open)}
                aria-expanded={showInstances}
                aria-controls={instancesPanelId}
                className="flex w-full items-center gap-3 px-3.5 py-3 text-left transition-colors duration-[var(--t-quick)] ease-[var(--ease-out)] hover:bg-hover/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40"
              >
                <span className="min-w-0 flex-1">
                  <span className="block text-small font-medium text-ink">
                    {de ? 'Automatisch in Instanzen' : 'Automatic in instances'}
                  </span>
                  <span className="mt-0.5 block text-micro text-ink-tertiary">{instanceSummary}</span>
                </span>
                <ChevronDown
                  className={`h-4 w-4 shrink-0 text-ink-tertiary transition-transform duration-[var(--t-quick)] ease-[var(--ease-out)] ${
                    showInstances ? 'rotate-180' : ''
                  }`}
                  aria-hidden
                />
              </button>

              {showInstances ? (
                <div id={instancesPanelId} className="border-t border-hairline">
                  {instances.map((instance) => {
                    const key = instanceKeyOf(instance)
                    const included = !excludedKeys.has(key.toLowerCase())
                    return (
                      <div key={key} className="flex items-center gap-3 px-3.5 py-2">
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-small text-ink-secondary">
                            {instance.name}
                          </span>
                          {key !== instance.name ? (
                            <span className="mt-0.5 block truncate text-micro text-ink-quaternary">{key}</span>
                          ) : null}
                          {statusText(key) ? (
                            <span className="mt-0.5 block truncate text-micro text-ink-tertiary">
                              {statusText(key)}
                            </span>
                          ) : null}
                        </span>
                        <Toggle
                          checked={included}
                          onChange={(next) => setInstanceIncluded(key, next)}
                          label={
                            de
                              ? `${instance.name}: Cosmetic-Pakete automatisch hinzufügen`
                              : `${instance.name}: add cosmetic packages automatically`
                          }
                        />
                      </div>
                    )
                  })}
                  {excludedCount > 0 ? (
                    <div className="border-t border-hairline px-2 py-1.5">
                      <button type="button" className={`${QUIET} w-full justify-start`} onClick={includeAllInstances}>
                        {de ? 'Alle wieder einschließen' : 'Include all again'}
                      </button>
                    </div>
                  ) : null}
                </div>
              ) : null}
            </section>
          ) : null}
        </aside>

        <section className={`min-w-0 overflow-hidden ${PANEL}`}>
          <header className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-b border-hairline px-4 py-3">
            <div role="tablist" aria-label="Cosmetics" className="flex items-center gap-1">
              {(
                [
                  {
                    id: 'installed',
                    label: de ? 'Installiert' : 'Installed',
                    count: installed.length,
                  },
                  { id: 'shop', label: 'Shop', count: shop?.items.length },
                ] as const
              ).map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  role="tab"
                  aria-selected={mode === entry.id}
                  onClick={() => (entry.id === 'shop' ? openShop() : setMode(entry.id))}
                  className={`inline-flex h-8 items-center gap-1.5 rounded-[8px] px-2.5 text-small transition-colors duration-[var(--t-quick)] ease-[var(--ease-out)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40 ${
                    mode === entry.id
                      ? 'text-ink'
                      : 'text-ink-tertiary hover:bg-hover hover:text-ink-secondary'
                  }`}
                >
                  {entry.label}
                  {typeof entry.count === 'number' ? (
                    <span
                      className={`text-micro tabular-nums ${
                        mode === entry.id ? 'text-accent' : 'text-ink-quaternary'
                      }`}
                    >
                      {entry.count}
                    </span>
                  ) : null}
                </button>
              ))}
            </div>

            <div className="flex items-center gap-3">
              <button
                type="button"
                className={QUIET}
                onClick={() => void refresh()}
                disabled={busy !== null || shopRefreshing}
                aria-label={de ? 'Neu laden' : 'Refresh'}
                title={de ? 'Neu laden' : 'Refresh'}
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${busy === 'refresh' || shopRefreshing ? 'animate-spin' : ''}`}
                  aria-hidden
                />
              </button>
            </div>
          </header>

          {error ? (
            <p role="alert" className="m-0 border-b border-hairline px-4 py-2 text-micro text-danger">
              {error}
            </p>
          ) : null}

          {shopProblem ? (
            <p
              role="status"
              title={shopProblem}
              className="m-0 border-b border-hairline px-4 py-2 text-micro leading-5 text-ink-tertiary"
            >
              {shop?.source === 'cache'
                ? de
                  ? 'GitHub ist gerade nicht erreichbar – angezeigt wird der zuletzt gespeicherte Katalog.'
                  : 'GitHub is unreachable right now – showing the last saved catalog.'
                : de
                  ? 'GitHub ist gerade nicht erreichbar – angezeigt wird der Katalog aus dem Launcher.'
                  : 'GitHub is unreachable right now – showing the launcher catalog.'}
            </p>
          ) : null}

          <div className="p-2">
            {mode === 'installed' ? (
              installed.length === 0 ? (
                <div className="px-5 py-14 text-center">
                  <Package className="mx-auto h-4 w-4 text-ink-quaternary" aria-hidden />
                  <p className="m-0 mt-3 text-small font-medium text-ink">
                    {de ? 'Noch nichts installiert' : 'Nothing installed yet'}
                  </p>
                  <p className="mx-auto mt-1 max-w-[280px] text-micro leading-5 text-ink-tertiary">
                    {de
                      ? 'Im Shop findest du Pakete, die direkt im Spiel auswählbar sind.'
                      : 'The shop has packages you can pick in game.'}
                  </p>
                  <button type="button" className={`${PRIMARY} mt-5`} onClick={openShop}>
                    <Store className="h-3.5 w-3.5" aria-hidden />
                    {de ? 'Zum Shop' : 'Open shop'}
                  </button>
                </div>
              ) : (
                <div className="flex flex-col gap-1">
                  {installed.map((entry) => {
                    const active = selection?.kind === 'installed' && selection.file === entry.file
                    return (
                      <button
                        key={entry.file}
                        type="button"
                        onClick={() => setSelection({ kind: 'installed', file: entry.file })}
                        aria-pressed={active}
                        className={`relative flex w-full items-center gap-3 rounded-[8px] py-2 pl-3 pr-3 text-left transition-colors duration-[var(--t-quick)] ease-[var(--ease-out)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40 ${
                          active ? 'bg-raised' : 'hover:bg-hover'
                        }`}
                      >
                        <span
                          className={`absolute inset-y-2 left-0 w-0.5 rounded-full ${
                            active ? 'bg-accent' : 'bg-transparent'
                          }`}
                          aria-hidden
                        />
                        <Artwork
                          image={imageByName.get(entry.name.toLowerCase()) ?? null}
                          slots={entry.slots}
                          active={active}
                        />
                        <span className="min-w-0 flex-1">
                          <span className="flex items-baseline gap-2">
                            <span className="truncate text-small text-ink">{entry.name}</span>
                            {entry.valid ? null : (
                              <span className="shrink-0 text-micro text-danger">
                                {de ? 'defekt' : 'broken'}
                              </span>
                            )}
                          </span>
                          <span className="mt-0.5 block truncate text-micro text-ink-quaternary">
                            {entry.rarity} · {slotLabel(entry.slots, de)}
                          </span>
                        </span>
                        <span className="shrink-0 text-micro tabular-nums text-ink-quaternary">
                          {(entry.bytes / 1024).toFixed(0)} KB
                        </span>
                      </button>
                    )
                  })}
                </div>
              )
            ) : shopLoading && !shop ? (
              <div className="flex min-h-[240px] items-center justify-center text-ink-tertiary">
                <Loader2 className="h-4 w-4 animate-spin" aria-hidden />
              </div>
            ) : shop && shop.items.length > 0 ? (
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 2xl:grid-cols-3">
                {shop.items.map((item) => {
                  const active = selection?.kind === 'shop' && selection.id === item.id
                  const owned = installedNames.has(item.name.toLowerCase())
                  return (
                    <button
                      key={item.id}
                      type="button"
                      onClick={() => setSelection({ kind: 'shop', id: item.id })}
                      aria-pressed={active}
                      className={`flex items-stretch gap-3 rounded-[8px] border p-2 text-left transition-colors duration-[var(--t-quick)] ease-[var(--ease-out)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40 ${
                        active
                          ? 'border-accent/40 bg-raised'
                          : 'border-hairline bg-surface/55 hover:border-stroke hover:bg-raised/55'
                      }`}
                    >
                      <Artwork
                        image={item.image}
                        slots={item.slots}
                        active={active}
                        className="h-[116px] w-[72px]"
                      />
                      <span className="flex min-w-0 flex-1 flex-col py-0.5">
                        <span className="flex items-start justify-between gap-2">
                          <span className="line-clamp-2 text-small font-medium text-ink">
                            {item.name}
                          </span>
                          {owned ? (
                            <Check
                              className="mt-0.5 h-3.5 w-3.5 shrink-0 text-accent"
                              aria-label={de ? 'Installiert' : 'Installed'}
                            />
                          ) : null}
                        </span>
                        <span className="mt-1 truncate text-micro text-ink-tertiary">
                          {[item.creator, slotLabel(item.slots, de)].filter(Boolean).join(' · ')}
                        </span>
                        <span className="mt-auto flex items-center justify-between gap-2 pt-2">
                          <Rarity rarity={item.rarity} />
                        </span>
                      </span>
                    </button>
                  )
                })}
              </div>
            ) : (
              <div className="px-5 py-14 text-center">
                <Store className="mx-auto h-4 w-4 text-ink-quaternary" aria-hidden />
                <p className="m-0 mt-3 text-small font-medium text-ink">
                  {de ? 'Shop ist leer' : 'Shop is empty'}
                </p>
                <p className="mx-auto mt-1 max-w-[320px] text-micro leading-5 text-ink-tertiary">
                                      {shopProblem
                      ? shopProblem
                      : de
                        ? 'Der Katalog enthält noch keine Pakete.'
                        : 'The catalog has no packages yet.'}
                </p>
              </div>
            )}
          </div>

          {mode === 'shop' && shop ? (
            <p className="m-0 border-t border-hairline px-4 py-2 text-micro text-ink-quaternary">
              {shop.source === 'remote'
                ? shop.via === 'cdn'
                  ? de
                    ? 'Katalog über den CDN-Spiegel (GitHub nicht erreichbar)'
                    : 'Catalog via CDN mirror (GitHub unreachable)'
                  : de
                    ? 'Katalog von GitHub'
                    : 'Catalog from GitHub'
                : shop.source === 'cache'
                  ? de
                    ? 'Zuletzt geladener Katalog (GitHub gerade nicht erreichbar)'
                    : 'Last loaded catalog (GitHub unreachable)'
                  : de
                    ? 'Katalog aus dem Launcher (GitHub nicht erreichbar)'
                    : 'Catalog bundled with the launcher (GitHub unreachable)'}
            </p>
          ) : null}
        </section>
      </div>

      <Dialog
        open={!!deleteTarget}
        onClose={() => setDeleteTarget(null)}
        title={de ? 'Cosmetic löschen' : 'Delete cosmetic'}
        titleId={deleteTitleId}
        closeLabel={de ? 'Schließen' : 'Close'}
        tone="danger"
        icon={<Trash2 className="h-4 w-4" />}
        footer={
          <>
            <button
              type="button"
              className={dialogButton.secondary}
              onClick={() => setDeleteTarget(null)}
            >
              {de ? 'Abbrechen' : 'Cancel'}
            </button>
            <button type="button" className={dialogButton.danger} onClick={() => void confirmDelete()}>
              {de ? 'Löschen' : 'Delete'}
            </button>
          </>
        }
      >
        <p className="m-0">
          {de
            ? `„${deleteTarget?.name ?? ''}“ verschwindet aus deiner Sammlung und aus allen Instanzen. Im Spiel ist es danach nicht mehr auswählbar.`
            : `“${deleteTarget?.name ?? ''}” leaves your library and every instance, so it can no longer be picked in game.`}
        </p>
      </Dialog>
    </>
  )
}
