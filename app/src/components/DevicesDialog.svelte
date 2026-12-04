<script lang="ts">
  import { onDestroy, onMount } from 'svelte'
  import {
    devices,
    failure,
    forgetTarget,
    forgetTrusted,
    inviteDevice,
    joinDevice,
    renameTrusted,
    type Invitation,
    type Overview,
  } from '../lib/api'
  import { refresh } from '../lib/devices.svelte'

  let { onclose }: { onclose: () => void } = $props()
  let dialog: HTMLDialogElement
  let overview = $state<Overview | null>(null)
  let error = $state<string | null>(null)

  // Letting a device send here: an optional name, then a code that lives ten minutes.
  let inviteLabel = $state('')
  let invitation = $state<Invitation | null>(null)
  let inviting = $state(false)
  let now = $state(Date.now())
  let copied = $state(false)
  const clock = setInterval(() => (now = Date.now()), 1000)
  onDestroy(() => clearInterval(clock))

  // Sending to another computer: its code, and what to call it.
  let code = $state('')
  let codeName = $state('')
  let joining = $state(false)
  let joined = $state<string | null>(null)

  // Renaming a device in place.
  let renaming = $state<string | null>(null)
  let newLabel = $state('')

  const date = (ms: number) => new Date(ms).toLocaleDateString(undefined, { dateStyle: 'medium' })

  const left = $derived.by(() => {
    if (!invitation) return ''
    const seconds = Math.max(0, Math.round((invitation.expires_ms - now) / 1000))
    return seconds === 0 ? 'This code has expired.' : `Works for ${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')} more, once.`
  })

  async function load() {
    try {
      overview = await devices()
    } catch (e) {
      error = failure(e).message
    }
  }

  onMount(() => {
    dialog.showModal()
    void load()
  })

  async function act(work: () => Promise<unknown>) {
    error = null
    try {
      await work()
    } catch (e) {
      error = failure(e).message
    }
    await load()
    await refresh()
  }

  async function invite() {
    inviting = true
    await act(async () => {
      invitation = await inviteDevice(inviteLabel.trim())
    })
    inviting = false
  }

  async function copyCode() {
    if (!invitation) return
    await navigator.clipboard.writeText(invitation.ticket)
    copied = true
    setTimeout(() => (copied = false), 2000)
  }

  async function join() {
    joining = true
    joined = null
    await act(async () => {
      joined = await joinDevice(code, codeName.trim())
      code = ''
      codeName = ''
    })
    joining = false
  }

  function startRename(id: string, label: string) {
    renaming = id
    newLabel = label
  }

  async function saveRename(id: string) {
    await act(() => renameTrusted(id, newLabel))
    renaming = null
  }
</script>

<dialog bind:this={dialog} onclose={onclose} aria-labelledby="devices-title">
  <h2 id="devices-title">My devices</h2>
  <p class="intro">
    Pair your own computers once, and send between them without a link. Each pairing goes one way: the
    computer that makes the code is the one that receives.
  </p>

  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <section aria-labelledby="send-to-title">
    <h3 id="send-to-title">Computers I send to</h3>
    {#if overview && overview.targets.length > 0}
      <ul>
        {#each overview.targets as target (target.id)}
          <li>
            <span class="name">{target.name}</span>
            <span class="meta">paired {date(target.paired_ms)}</span>
            <button class="quiet small" onclick={() => act(() => forgetTarget(target.id))}>Forget</button>
          </li>
        {/each}
      </ul>
    {:else if overview}
      <p class="hint">None yet. On the other computer, open My devices and choose Let a device send here, then paste its code below.</p>
    {/if}
    <form
      class="join"
      onsubmit={(e) => {
        e.preventDefault()
        void join()
      }}
    >
      <label class="field wide">
        <span>Code from the other computer</span>
        <input class="mono" bind:value={code} placeholder="sluice1…" autocomplete="off" spellcheck="false" />
      </label>
      <label class="field">
        <span>Name it (optional)</span>
        <input bind:value={codeName} placeholder="Desktop" maxlength="64" />
      </label>
      <button class="quiet" type="submit" disabled={joining || code.trim() === ''}>
        {joining ? 'Pairing…' : 'Pair'}
      </button>
    </form>
    {#if joined}<p class="hint" role="status">Paired with {joined}. Choose it under Send to.</p>{/if}
  </section>

  <section aria-labelledby="receive-from-title">
    <h3 id="receive-from-title">Devices that can send here</h3>
    {#if overview && overview.trusted.length > 0}
      <ul>
        {#each overview.trusted as device (device.id)}
          <li>
            {#if renaming === device.id}
              <form
                class="rename"
                onsubmit={(e) => {
                  e.preventDefault()
                  void saveRename(device.id)
                }}
              >
                <input bind:value={newLabel} maxlength="64" aria-label="New name for {device.label}" />
                <button class="quiet small" type="submit">Save</button>
                <button class="quiet small" type="button" onclick={() => (renaming = null)}>Cancel</button>
              </form>
            {:else}
              <span class="name">{device.label}</span>
              <span class="meta">paired {date(device.paired_ms)}</span>
              <button class="quiet small" onclick={() => startRename(device.id, device.label)}>Rename</button>
              <button class="quiet small" onclick={() => act(() => forgetTrusted(device.id))}>Remove</button>
            {/if}
          </li>
        {/each}
      </ul>
      <p class="hint">
        {overview.listening
          ? 'Sluice keeps running in the tray when you close the window, so these devices can reach it.'
          : 'Sluice will listen for these devices the next time it starts.'}
        What they send lands in your received-files folder, up to 10 GB at a time.
      </p>
    {:else if overview}
      <p class="hint">None yet. A device you add here can send into your received-files folder at any time, and nothing else.</p>
    {/if}

    {#if invitation}
      <div class="invitation">
        <div class="qr" aria-hidden="true">{@html invitation.qr}</div>
        <div class="code">
          <p class="lead">On the other computer, open My devices and paste this code under Computers I send to.</p>
          <p class="mono ticket">{invitation.ticket}</p>
          <div class="row">
            <button class="gate" onclick={copyCode}>{copied ? 'Code copied' : 'Copy the code'}</button>
            <button class="quiet" onclick={() => (invitation = null)}>Done</button>
          </div>
          <p class="hint" aria-live="polite">{left}</p>
        </div>
      </div>
    {:else}
      <form
        class="join"
        onsubmit={(e) => {
          e.preventDefault()
          void invite()
        }}
      >
        <label class="field wide">
          <span>Name of the device you are adding (optional)</span>
          <input bind:value={inviteLabel} placeholder="Laptop" maxlength="64" />
        </label>
        <button class="quiet" type="submit" disabled={inviting}>
          {inviting ? 'Getting ready…' : 'Let a device send here'}
        </button>
      </form>
    {/if}
  </section>

  <div class="actions">
    <button class="quiet" onclick={onclose}>Close</button>
  </div>
</dialog>

<style>
  dialog {
    width: min(38rem, calc(100vw - 2rem));
    max-height: calc(100vh - 2rem);
    padding: var(--space-3);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-l);
    background: var(--stone);
    color: var(--ink);
  }
  dialog::backdrop {
    background: rgb(5 15 21 / 0.6);
  }
  h2 {
    font-size: var(--step-2);
  }
  h3 {
    margin-bottom: 0.5rem;
    font-size: var(--step-1);
  }
  .intro {
    margin: 0.4rem 0 var(--space-2);
    color: var(--mist);
  }
  section {
    display: grid;
    gap: 0.6rem;
    padding: var(--space-2) 0;
    border-top: 1px solid var(--line);
  }
  ul {
    display: grid;
    gap: 0.35rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.45rem 0.7rem;
    border-radius: var(--radius-s);
    background: var(--stone-2);
  }
  .name {
    font-weight: 600;
  }
  .meta {
    flex: 1;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .rename {
    display: flex;
    flex: 1;
    gap: 0.4rem;
  }
  .rename input {
    flex: 1;
  }
  .join {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 0.6rem;
  }
  .field {
    display: grid;
    gap: 0.25rem;
    font-size: var(--step--1);
    color: var(--mist);
  }
  .field.wide {
    flex: 1;
    min-width: 14rem;
  }
  input {
    padding: 0.45rem 0.65rem;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
    background: var(--field);
    color: var(--ink);
  }
  .mono {
    font-family: var(--mono);
  }
  .hint {
    margin: 0;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .error {
    margin: 0;
    padding: 0.6rem 0.8rem;
    border-radius: var(--radius-s);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--step--1);
  }
  /* The code waits like a ticket at the gate: QR for a phone or a camera, text for a paste. */
  .invitation {
    display: grid;
    grid-template-columns: 9rem 1fr;
    gap: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--brass);
    border-radius: var(--radius-m);
    background: var(--brass-soft);
  }
  .qr {
    color: var(--ink);
  }
  .qr :global(svg) {
    width: 100%;
    height: auto;
  }
  .code {
    display: grid;
    align-content: start;
    gap: 0.5rem;
    min-width: 0;
  }
  .lead {
    margin: 0;
    font-weight: 600;
  }
  .ticket {
    margin: 0;
    overflow-wrap: anywhere;
    font-size: var(--step--1);
    max-height: 4.5rem;
    overflow: auto;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
  .small {
    padding: 0.2rem 0.55rem;
    font-size: var(--step--1);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
  @media (max-width: 520px) {
    .invitation {
      grid-template-columns: 1fr;
    }
    .qr {
      max-width: 10rem;
    }
  }
</style>
