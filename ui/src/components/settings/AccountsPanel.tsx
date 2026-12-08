import React, { useCallback, useEffect, useRef, useState } from 'react'
import { translations } from '../../lib/translations';
import { AlertTriangle, Check, LogIn, LogOut, Plus, RefreshCw, UserRound } from 'lucide-react'
import type { AccountSession } from '../../lib/accountSession'
import type { AccountView } from '../../electron'
import {
  Button,
  ConfirmButton,
  SettingsCard,
  type Lang,
} from './SettingsPrimitives'
import { cx, t } from './settingsUtils'
import { authErrorText } from '../../lib/authErrors'
import posthog from '../../lib/posthog'

type Busy = 'login' | 'refresh' | 'signout' | 'switch' | 'remove' | null

function readableError(error: unknown, lang: Lang): string {
  const message = error instanceof Error ? error.message : String(error)
  const raw = message.replace(/^Error invoking remote method '[^']+':\s*(?:Error:\s*)?/, '')
  return authErrorText(raw, lang)
}

export function AccountsPanel({
  lang,
  session,
}: {
  lang: Lang
  session: AccountSession
}) {
  const status = session.status
  const [busy, setBusy] = useState<Busy>(null)
  const [error, setError] = useState('')
  const [success, setSuccess] = useState('')
  const [accounts, setAccounts] = useState<AccountView[]>([])
  const successTimer = useRef<number | undefined>(undefined)

  const announceSuccess = (message: string) => {
    setSuccess(message)
    window.clearTimeout(successTimer.current)
    successTimer.current = window.setTimeout(() => setSuccess(''), 8000)
  }

  useEffect(() => () => window.clearTimeout(successTimer.current), [])

  const loadAccounts = useCallback(async () => {
    try {
      const list = await window.electronAPI?.accounts?.list()
      if (Array.isArray(list)) setAccounts(list)
    } catch {
      // The single-account card stays usable when the list cannot be read.
    }
  }, [])

  const { reload } = session
  useEffect(() => {
    void reload()
  }, [reload])

  useEffect(() => {
    let active = true
    window.electronAPI?.accounts
      ?.list()
      .then((list) => {
        if (active && Array.isArray(list)) setAccounts(list)
      })
      .catch(() => {
        // The single-account card stays usable when the list cannot be read.
      })
    return () => {
      active = false
    }
  }, [status?.account?.id])

  const signIn = async () => {
    setError('')
    setSuccess('')
    setBusy('login')
    try {
      const next = await window.electronAPI?.auth.login?.()
      if (next) session.apply(next)
      await loadAccounts()
      if (next?.signedIn) {
        posthog.capture('microsoft_sign_in_completed', {
          token_store_degraded: Boolean(next.tokenStoreDegraded),
        })
        announceSuccess(
          next.tokenStoreDegraded
            ? t(
                lang,
                'Angemeldet – die Sitzung gilt nur bis zum Beenden des Launchers.',
                'Signed in – the session lasts only until the launcher closes.',
              )
            : t(
                lang,
                'Erfolgreich mit Microsoft angemeldet.',
                'Successfully signed in with Microsoft.',
              ),
        )
      }
    } catch (err) {
      const message = readableError(err, lang)
      if (!/abgebrochen|aborted|cancel/i.test(message)) setError(message)
    } finally {
      setBusy(null)
    }
  }

  const cancelLogin = async () => {
    try {
      await window.electronAPI?.auth.cancel?.()
    } catch {
      // Cancelling is best-effort; the pending login promise reports its own outcome.
    }
  }

  const refreshSession = async () => {
    setError('')
    setBusy('refresh')
    try {
      const next = await window.electronAPI?.auth.refresh?.(status?.account?.id)
      if (next) session.apply(next)
      if (next?.signedIn) {
        announceSuccess(t(lang, 'Sitzung aktualisiert.', 'Session refreshed.'))
      } else if (next) {
        setError(
          t(
            lang,
            'Die Microsoft-Sitzung ist abgelaufen. Bitte melde dich erneut an.',
            'Your Microsoft session expired. Please sign in again.',
          ),
        )
      }
    } catch (err) {
      setError(readableError(err, lang))
    } finally {
      setBusy(null)
    }
  }

  const switchAccount = async (id: string) => {
    if (busy !== null) return
    setError('')
    setBusy('switch')
    try {
      const list = await window.electronAPI?.accounts?.setActive?.(id)
      if (Array.isArray(list)) setAccounts(list)
      const next = await window.electronAPI?.auth.status?.()
      if (next) session.apply(next)
      announceSuccess(t(lang, 'Konto gewechselt.', 'Account switched.'))
    } catch (err) {
      setError(readableError(err, lang))
    } finally {
      setBusy(null)
    }
  }

  const removeAccount = async (id: string) => {
    if (busy !== null) return
    setError('')
    setBusy('remove')
    try {
      const list = await window.electronAPI?.accounts?.remove?.(id)
      if (Array.isArray(list)) setAccounts(list)
      const next = await window.electronAPI?.auth.status?.()
      if (next) session.apply(next)
    } catch (err) {
      setError(readableError(err, lang))
    } finally {
      setBusy(null)
    }
  }

  const signOut = async () => {
    setError('')
    setSuccess('')
    setBusy('signout')
    try {
      const next = await window.electronAPI?.auth.signOut?.(status?.account?.id)
      if (next && !next.error) posthog.capture('microsoft_sign_out_completed')
      if (next) session.apply(next)
      // Bleibt die Sitzung trotz Abmelden gespeichert, wäre „abgemeldet“
      // gelogen – der nächste Start meldet wieder an.
      if (next?.error) {
        setError(
          t(
            lang,
            'Die Sitzung konnte nicht entfernt werden. Bitte prüfe die Schreibrechte des Launcher-Ordners.',
            'The session could not be removed. Please check write access to the launcher folder.',
          ),
        )
      }
    } catch (err) {
      setError(readableError(err, lang))
    } finally {
      setBusy(null)
    }
  }

  const account = status?.account ?? null
  const signedIn = Boolean(status?.signedIn && account)
  const loginPending = busy === 'login'

  if (session.unavailable) {
    return (
      <div className="flex items-start gap-2.5 rounded-md border border-warning/25 bg-warning/5 px-4 py-3 text-mini leading-5 text-warning">
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
        <div>
          <p className="m-0 font-medium">{t(lang, 'Microsoft-Anmeldung nicht verfügbar', 'Microsoft sign-in unavailable')}</p>
          <p className="m-0 mt-1 text-ink-secondary">
            {t(
              lang,
              'Der Launcher-Core wurde nicht geladen. Starte den Launcher neu, um dich anzumelden.',
              'The launcher core failed to load. Restart the launcher to sign in.',
            )}
          </p>
        </div>
      </div>
    )
  }

  return (
    <div className="flex flex-col gap-4">
      {error && (
        <div className="flex items-start gap-2.5 rounded-md border border-danger/25 bg-danger/5 px-4 py-3 text-mini leading-5 text-danger">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
          <span>{error}</span>
        </div>
      )}
      {success && (
        <div className="flex items-start gap-2.5 rounded-md border border-success/25 bg-success/5 px-4 py-3 text-mini leading-5 text-success">
          <Check className="mt-0.5 h-4 w-4 shrink-0" />
          <span>{success}</span>
        </div>
      )}

      {/* Ein sichtbarer Hinweis statt einer leicht zu übersehenden Zeile im
          Kontokasten: Wer die Meldung nicht sieht, denkt sonst, das Konto sei
          dauerhaft gespeichert. */}
      {status?.tokenStoreDegraded && (
        <div className="flex items-start gap-2.5 rounded-lg border border-warning/40 bg-warning/10 px-4 py-3 text-mini leading-5 text-warning">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
          <div className="min-w-0">
            <p className="m-0 font-medium">
              {t(lang, 'Die Sitzung kann nicht dauerhaft gespeichert werden', 'The session cannot be saved permanently')}
            </p>
            <p className="m-0 mt-1 text-ink-secondary">
              {t(
                lang,
                'Dein Microsoft-Konto bleibt nur bis zum Beenden des Launchers angemeldet.',
                'Your Microsoft account stays signed in only until the launcher closes.',
              )}
            </p>
          </div>
        </div>
      )}

      {signedIn && account ? (
        <section className="overflow-hidden rounded-[var(--r-xl)] border border-hairline bg-canvas">
          <div className="flex flex-wrap items-center gap-4 px-5 py-5">
            <img
              src={account.avatar}
              alt={account.name}
              width={64}
              height={64}
              className="h-16 w-16 shrink-0 rounded-lg border border-hairline bg-root object-cover [image-rendering:pixelated]"
              onError={(event) => {
                ;(event.target as HTMLImageElement).style.visibility = 'hidden'
              }}
            />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2.5">
                <h3 className="m-0 truncate text-title3 font-medium text-ink">{account.name}</h3>
                <span className="inline-flex items-center gap-1.5 text-micro text-success">
                  <span className="h-1.5 w-1.5 rounded-full bg-success" />
                  {t(lang, 'Angemeldet', 'Signed in')}
                </span>
              </div>
              <p className="m-0 mt-0.5 text-mini text-ink-secondary">Microsoft</p>
              <p className="m-0 mt-1 flex flex-wrap items-center gap-2 text-micro text-ink-tertiary">
                <span>UUID</span>
                <span className="font-mono text-ink-quaternary">{account.uuid}</span>
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-end gap-2 border-t border-hairline px-5 py-3">
            {account && (
              <Button
                variant="secondary"
                icon={<RefreshCw className={cx('h-3.5 w-3.5', busy === 'refresh' && 'animate-spin')} />}
                onClick={() => void refreshSession()}
                disabled={busy !== null}
              >
                {busy === 'refresh'
                  ? t(lang, 'Wird erneuert …', 'Refreshing …')
                  : t(lang, 'Sitzung aktualisieren', 'Refresh session')}
              </Button>
            )}
            <ConfirmButton
              variant="secondary"
              onConfirm={() => void signOut()}
              confirmLabel={t(lang, 'Wirklich abmelden?', 'Really sign out?')}
              icon={<LogOut className="h-3 w-3" />}
            >
              {busy === 'signout'
                ? t(lang, 'Wird abgemeldet …', 'Signing out …')
                : t(lang, 'Abmelden', 'Sign out')}
            </ConfirmButton>
          </div>
        </section>
      ) : (
        <SettingsCard
          title={t(lang, 'Microsoft-Konto', 'Microsoft account')}
          description={t(
            lang,
            'Für Online-Spiel, Realms und dein Minecraft-Profil.',
            'For online play, Realms and your Minecraft profile.',
          )}
        >
          <div className="flex flex-col gap-4 px-5 py-5 sm:flex-row sm:items-center">
            <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-lg border border-hairline bg-root text-ink-tertiary">
              <UserRound className="h-6 w-6" />
            </div>
            <div className="min-w-0 flex-1">
              <p className="m-0 text-small font-medium text-ink">
                {t(lang, 'Noch kein Konto verbunden', 'No account connected yet')}
              </p>
              <p className="m-0 mt-1 max-w-[52ch] text-mini leading-5 text-ink-secondary">
                {t(
                  lang,
                  'Bamboo öffnet deinen Browser für die Anmeldung bei Microsoft.',
                  'Bamboo opens your browser for Microsoft sign-in.',
                )}
              </p>
            </div>

            {loginPending ? (
              <div className="flex flex-col items-start gap-2 sm:items-end">
                <span className="inline-flex items-center gap-2 text-mini font-medium text-accent">
                  <span className="h-3.5 w-3.5 animate-spin rounded-full border-2 border-accent/30 border-t-accent" />
                  {t(lang, 'Warte auf Bestätigung …', 'Waiting for confirmation …')}
                </span>
                <Button variant="ghost" size="sm" onClick={() => void cancelLogin()}>
                  {translations[lang].common.cancel}
                </Button>
              </div>
            ) : (
              <Button
                variant="primary"
                icon={<LogIn className="h-3.5 w-3.5" />}
                onClick={() => void signIn()}
                disabled={busy !== null}
              >
                {t(lang, 'Mit Microsoft anmelden', 'Sign in with Microsoft')}
              </Button>
            )}
          </div>
        </SettingsCard>
      )}

      {signedIn && (
        <SettingsCard
          title={t(lang, 'Konten', 'Accounts')}
          description={t(
            lang,
            'Wechsle zwischen verbundenen Microsoft-Konten oder füge ein weiteres hinzu.',
            'Switch between connected Microsoft accounts or add another one.',
          )}
        >
          <div className="flex flex-col gap-2 px-5 py-4">
            {accounts.map((entry) => {
              const active = entry.id === account?.id
              return (
                <div
                  key={entry.id}
                  className="flex items-center gap-3 rounded-[var(--r-md)] border border-hairline px-3 py-2"
                >
                  {entry.avatar ? (
                    <img
                      src={entry.avatar}
                      alt=""
                      className="h-8 w-8 shrink-0 rounded-md border border-hairline bg-root [image-rendering:pixelated]"
                    />
                  ) : (
                    <UserRound className="h-8 w-8 shrink-0 rounded-md border border-hairline p-1.5 text-ink-tertiary" />
                  )}
                  <div className="min-w-0 flex-1">
                    <p className="m-0 truncate text-small font-medium text-ink">{entry.name}</p>
                    <p className="m-0 text-micro text-ink-tertiary">
                      {entry.type === 'microsoft' ? 'Microsoft' : entry.type}
                    </p>
                  </div>
                  {active ? (
                    <span className="inline-flex items-center gap-1.5 text-micro text-success">
                      <span className="h-1.5 w-1.5 rounded-full bg-success" />
                      {t(lang, 'Aktiv', 'Active')}
                    </span>
                  ) : (
                    <>
                      <Button
                        variant="secondary"
                        size="sm"
                        onClick={() => void switchAccount(entry.id)}
                        disabled={busy !== null}
                      >
                        {t(lang, 'Wechseln', 'Switch')}
                      </Button>
                      <button
                        type="button"
                        onClick={() => void removeAccount(entry.id)}
                        disabled={busy !== null}
                        aria-label={t(lang, 'Konto entfernen', 'Remove account')}
                        className="text-ink-quaternary hover:text-danger cursor-pointer disabled:opacity-40"
                      >
                        <LogOut className="h-3.5 w-3.5" />
                      </button>
                    </>
                  )}
                </div>
              )
            })}

            <div className="mt-1 flex items-center justify-between gap-3">
              <span className="text-micro text-ink-tertiary">
                {t(lang, 'Ein Konto ist immer aktiv.', 'One account is always active.')}
              </span>
              <Button
                variant="secondary"
                size="sm"
                icon={<Plus className="h-3 w-3" />}
                onClick={() => void signIn()}
                disabled={busy !== null}
              >
                {t(lang, 'Weiteres Konto', 'Add another account')}
              </Button>
            </div>
          </div>
        </SettingsCard>
      )}
    </div>
  )
}
