// Formatting and ticket text, shared by the app and the daemon's page. Nothing here talks to an
// engine.

const units = ['bytes', 'KB', 'MB', 'GB', 'TB']
export function size(bytes: number): string {
  let value = Number(bytes || 0)
  let unit = 0
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000
    unit += 1
  }
  return unit === 0 ? `${value} ${value === 1 ? 'byte' : 'bytes'}` : `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`
}

export const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`

/** The ticket in pasted text: the text itself, or the part after `#` of a shared link. */
export const ticketIn = (text: string) => {
  const trimmed = text.trim()
  const at = trimmed.indexOf('#')
  return at >= 0 ? trimmed.slice(at + 1) : trimmed
}

/** Whether pasted text holds a ticket, before the engine checks it properly. */
export const looksLikeTicket = (text: string) => /^sluice1[0-9a-z]{20,}$/i.test(ticketIn(text))

/** The page that receives a ticket from a link; the ticket rides in the fragment. */
export const SHARE_PAGE = 'https://sluicedrop.com/r#'
