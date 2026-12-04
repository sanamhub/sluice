// The computers this app sends to, shared by the send panel and the devices dialog.

import { devices, type Target } from './api'

export const paired = $state<{ targets: Target[] }>({ targets: [] })

export async function refresh() {
  try {
    paired.targets = (await devices()).targets
  } catch {
    // A list that cannot be read leaves the send panel as it was; the dialog shows the error.
  }
}
