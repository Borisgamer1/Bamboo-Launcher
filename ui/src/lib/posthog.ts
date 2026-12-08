import posthog from 'posthog-js'

const token = import.meta.env.VITE_PUBLIC_POSTHOG_PROJECT_TOKEN as string | undefined
const host = import.meta.env.VITE_PUBLIC_POSTHOG_HOST as string | undefined

function missing(name: string): void {
  // Development fails loudly; production stays a silent no-op.
  if (import.meta.env.DEV) {
    throw new Error(
      `${name} variable required by PostHog is missing or un-configured, this causes events to be silently missed. This error stops appearing once ${name} is configured`,
    )
  }
}

if (token && host) {
  posthog.init(token, {
    api_host: host,
    defaults: '2025-05-24',
    // Global handler: captures uncaught errors and unhandled rejections as $exception events.
    capture_exceptions: true,
    // Structured logs: only lines sent through appLog() below are exported;
    // console autocapture (logs.captureConsoleLogs) stays off.
    logs: {
      serviceName: 'bamboo-launcher-ui',
      environment: import.meta.env.MODE,
    },
  })
} else {
  if (!token) missing('VITE_PUBLIC_POSTHOG_PROJECT_TOKEN')
  if (!host) missing('VITE_PUBLIC_POSTHOG_HOST')
}

type LogAttributes = Parameters<typeof posthog.logger.info>[1]

/**
 * Dedicated structured-log channel for PostHog Logs. No-op when PostHog is not configured.
 * Keep attributes to ids, versions, codes and counts: no names, paths or error bodies.
 */
export const appLog = {
  info(message: string, attributes?: LogAttributes): void {
    if (posthog.__loaded) posthog.logger.info(message, attributes)
  },
  warn(message: string, attributes?: LogAttributes): void {
    if (posthog.__loaded) posthog.logger.warn(message, attributes)
  },
  error(message: string, attributes?: LogAttributes): void {
    if (posthog.__loaded) posthog.logger.error(message, attributes)
  },
}

let identifiedId: string | null = null

/**
 * Ties everything the app reports to the signed-in account. Called with the account the
 * session currently holds (or null when signed out). The distinct id is the stable
 * Minecraft profile uuid; the username is a person property, never an id.
 */
export function syncPostHogIdentity(account: { id: string; uuid?: string; username: string; type: string } | null): void {
  if (!posthog.__loaded) return
  if (!account) {
    if (identifiedId !== null) {
      posthog.reset()
      identifiedId = null
    }
    return
  }
  const distinctId = account.uuid || account.id
  if (!distinctId || distinctId === identifiedId) return
  // Switching directly between accounts starts clean before the new identify.
  if (identifiedId !== null) posthog.reset()
  posthog.identify(distinctId, {
    name: account.username,
    account_type: account.type,
  })
  identifiedId = distinctId
}

export default posthog
