<script lang="ts">
  import { onMount } from 'svelte'
  import { getCurrentWebview } from '@tauri-apps/api/webview'
  import { open } from '@tauri-apps/plugin-dialog'
  import { send, failure, type Ready } from '../lib/api'
  import { track } from '../lib/transfers.svelte'
  import TicketCard from './TicketCard.svelte'

  let over = $state(false)
  let preparing = $state<string[] | null>(null)
  let ready = $state<Ready | null>(null)
  let error = $state<string | null>(null)

  function label(paths: string[]) {
    const name = paths[0].split(/[\\/]/).pop() ?? paths[0]
    return paths.length === 1 ? name : `${name} and ${paths.length - 1} more`
  }

  async function start(paths: string[]) {
    if (paths.length === 0 || preparing) return
    error = null
    ready = null
    preparing = paths
    try {
      const result = await send(paths)
      track(result.id, 'send', label(paths))
      ready = result
    } catch (e) {
      error = failure(e).message
    } finally {
      preparing = null
    }
  }

  async function pick(directory: boolean) {
    const chosen = await open({ multiple: !directory, directory })
    if (chosen === null) return
    await start(Array.isArray(chosen) ? chosen : [chosen])
  }

  onMount(() => {
    const unlisten = getCurrentWebview().onDragDropEvent((event) => {
      const kind = event.payload.type
      if (kind === 'enter' || kind === 'over') over = true
      else if (kind === 'leave') over = false
      else if (kind === 'drop') {
        over = false
        void start(event.payload.paths)
      }
    })
    return () => void unlisten.then((stop) => stop())
  })
</script>

<section class="lock" aria-labelledby="send-title">
  <h2 id="send-title">Send</h2>

  {#if ready}
    <TicketCard {ready} onagain={() => (ready = null)} />
  {:else}
    <div class="gates" class:open={over || preparing !== null} aria-hidden="true">
      <span class="leaf left"></span>
      <span class="leaf right"></span>
    </div>
    {#if preparing}
      <p class="lead" aria-live="polite">Reading and checking {label(preparing)}…</p>
      <p class="hint">Every block is fingerprinted once, so the receiver can verify it.</p>
    {:else}
      <p class="lead">Drop files or a folder here</p>
      <div class="actions">
        <button class="gate" onclick={() => pick(false)}>Choose files</button>
        <button class="quiet" onclick={() => pick(true)}>Choose a folder</button>
      </div>
    {/if}
    {#if error}
      <p class="error" role="alert">{error}</p>
    {/if}
  {/if}
</section>

<style>
  .lock {
    display: grid;
    align-content: start;
    justify-items: center;
    gap: var(--space-2);
    min-height: 22rem;
    padding: var(--space-3);
    background: var(--stone);
    border: 1px solid var(--line);
    border-radius: var(--radius-l);
    text-align: center;
  }
  h2 {
    justify-self: start;
    font-size: var(--step-2);
  }
  /* Two gate leaves, drawn from the logo, that part when something is dragged over or read. */
  .gates {
    display: flex;
    gap: 0.6rem;
    margin-top: var(--space-2);
    height: 5.5rem;
  }
  .leaf {
    width: 3rem;
    background: var(--line-strong);
    transition: transform 320ms cubic-bezier(0.2, 0.8, 0.2, 1), background 320ms;
  }
  .leaf.left {
    clip-path: polygon(0 0, 100% 42%, 100% 58%, 0 100%);
  }
  .leaf.right {
    clip-path: polygon(0 42%, 100% 0, 100% 100%, 0 58%);
    background: var(--water-deep);
  }
  .open .left {
    transform: translateX(-0.9rem);
  }
  .open .right {
    transform: translateX(0.9rem);
    background: var(--water);
  }
  .lead {
    margin: 0;
    font-size: var(--step-1);
    font-weight: 600;
  }
  .hint {
    margin: 0;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--space-1);
  }
  .error {
    margin: 0;
    padding: 0.6rem 0.8rem;
    border-radius: var(--radius-s);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--step--1);
  }
</style>
