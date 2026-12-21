import type { AppUpdate } from './api'

export const day = 24 * 60 * 60 * 1000
const retry = 60 * 60 * 1000
export const dailyKey = 'liteamp.updates.daily'
export const cacheKey = 'liteamp.updates.last'
export const reminderKey = 'liteamp.updates.reminder'

type Check = { version: string; attempted: number; checked: boolean; latest: AppUpdate | null }

export function nextCheck(attempted: number, checked: boolean, now = Date.now()) {
  return attempted > now ? 0 : Math.max(0, attempted + (checked ? day : retry) - now)
}

// Both WebViews share the same last check. An old or unsuccessful check must
// never announce a withdrawn release or tell the user they are up to date.
export function cachedCheck(raw: string | null, version: string, now = Date.now()): Check | null {
  try {
    const value = JSON.parse(raw ?? 'null')
    if (value?.version !== version || !Number.isFinite(value.attempted) ||
        typeof value.checked !== 'boolean' || !nextCheck(value.attempted, value.checked, now)) return null
    if (!value.checked) return { version, attempted: value.attempted, checked: false, latest: null }
    const offer = value.latest
    if (offer !== null && (typeof offer?.version !== 'string' || offer.version === version ||
        !/^\d+\.\d+\.\d+(-(beta|rc)\.[1-9]\d*)?$/.test(offer.version) ||
        !Number.isSafeInteger(offer.size) || offer.size <= 0)) return null
    return value
  } catch {
    return null
  }
}

export function reminderDelay(raw: string | null, version: string, now = Date.now()) {
  try {
    const reminder = JSON.parse(raw ?? 'null')
    if (reminder?.version !== version || !Number.isFinite(reminder.until)) return 0
    const delay = reminder.until - now
    return delay > 0 && delay <= day ? delay : 0
  } catch {
    return 0
  }
}
