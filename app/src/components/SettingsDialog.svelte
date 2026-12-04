<script lang="ts">
  import { onMount } from 'svelte'
  import { open } from '@tauri-apps/plugin-dialog'
  import {
    addToClaudeDesktop,
    assistants,
    failure,
    getSettings,
    setSettings,
    type Assistants,
    type Settings,
  } from '../lib/api'

  let { onclose }: { onclose: () => void } = $props()
  let dialog: HTMLDialogElement
  let settings = $state<Settings | null>(null)
  let mode = $state<'n0' | 'none' | 'own'>('n0')
  let url = $state('')
  let error = $state<string | null>(null)
  let ai = $state<Assistants | null>(null)
  let aiNote = $state<string | null>(null)
  let copiedLine = $state(false)

  onMount(async () => {
    dialog.showModal()
    const loaded = await getSettings()
    mode = loaded.relay === 'n0' || loaded.relay === 'none' ? loaded.relay : 'own'
    url = mode === 'own' ? loaded.relay : ''
    settings = loaded
    ai = await assistants().catch(() => null)
  })

  async function addClaude() {
    aiNote = null
    try {
      const path = await addToClaudeDesktop()
      aiNote = `Added to ${path}. Restart Claude Desktop to use it.`
      ai = await assistants()
    } catch (e) {
      aiNote = failure(e).message
    }
  }

  async function copyLine(line: string) {
    await navigator.clipboard.writeText(line)
    copiedLine = true
    setTimeout(() => (copiedLine = false), 2000)
  }

  async function chooseInbox() {
    const chosen = await open({ directory: true })
    if (typeof chosen === 'string' && settings) settings.inbox = chosen
  }

  async function save() {
    if (!settings) return
    error = null
    try {
      await setSettings({ ...settings, relay: mode === 'own' ? url.trim() : mode })
      onclose()
    } catch (e) {
      error = failure(e).message
    }
  }
</script>

<dialog bind:this={dialog} onclose={onclose} aria-labelledby="settings-title">
  <h2 id="settings-title">Settings</h2>
  {#if settings}
    <fieldset>
      <legend>How to reach the other computer</legend>
      <label><input type="radio" bind:group={mode} value="n0" /> Through public relays, so it works between any two networks</label>
      <label><input type="radio" bind:group={mode} value="none" /> Directly only, when both are on the same network</label>
      <label><input type="radio" bind:group={mode} value="own" /> Through my own relay</label>
      {#if mode === 'own'}
        <input class="url" type="url" placeholder="https://relay.example.com" aria-label="Relay address" bind:value={url} />
      {/if}
      <p class="hint">A relay only passes along encrypted bytes it cannot read. Most transfers go direct once both sides find each other.</p>
    </fieldset>

    <fieldset>
      <legend>Where received files go</legend>
      <p class="path">{settings.inbox || 'Downloads, in a Sluice folder'}</p>
      <button class="quiet" onclick={chooseInbox}>Choose a folder</button>
    </fieldset>

    <fieldset>
      <legend>When a send stops</legend>
      <label><input type="radio" bind:group={settings.keep} value={null} /> After the first person has it</label>
      <label><input type="radio" bind:group={settings.keep} value={0} /> When I stop it, so several people can take it</label>
    </fieldset>

    {#if ai?.command}
      <fieldset>
        <legend>AI assistants</legend>
        <p class="hint">
          An assistant can send and receive for you, inside your received-files folder only.
        </p>
        <div class="row">
          <button class="quiet" onclick={addClaude}>
            {ai.claude_desktop ? 'Update in Claude Desktop' : 'Add to Claude Desktop'}
          </button>
          {#if ai.claude_code}
            <button class="quiet" onclick={() => copyLine(ai!.claude_code!)}>
              {copiedLine ? 'Command copied' : 'Copy the Claude Code command'}
            </button>
          {/if}
        </div>
        {#if aiNote}<p class="hint" role="status">{aiNote}</p>{/if}
      </fieldset>
    {/if}

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="actions">
      <button class="quiet" onclick={onclose}>Cancel</button>
      <button class="gate" onclick={save}>Save settings</button>
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: min(34rem, calc(100vw - 2rem));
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
    margin-bottom: var(--space-2);
    font-size: var(--step-2);
  }
  fieldset {
    display: grid;
    gap: 0.45rem;
    margin: 0 0 var(--space-2);
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: 0.4rem;
    font-weight: 650;
  }
  label {
    display: flex;
    gap: 0.5rem;
    align-items: baseline;
  }
  .url {
    padding: 0.5rem 0.7rem;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
    background: var(--basin-deep);
    font-family: var(--mono);
  }
  .hint,
  .path {
    margin: 0;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .error {
    color: var(--danger);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-1);
  }
  fieldset > .quiet {
    justify-self: start;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
</style>
