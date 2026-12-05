<script lang="ts">
  import { onMount } from 'svelte'
  import { open } from '@tauri-apps/plugin-dialog'
  import {
    inspect,
    receive,
    failure,
    looksLikeTicket,
    onOpenTicket,
    size,
    takeOpenedTicket,
    type Listed,
  } from '../lib/api'
  import { track } from '../lib/transfers.svelte'
  import { retryable } from '../lib/rows.svelte'

  let text = $state('')
  let checking = $state(false)
  let offer = $state<Listed[] | null>(null)
  let error = $state<string | null>(null)
  let out = $state<string | null>(null)

  const files = $derived(offer?.filter((e) => e.kind === 'file') ?? [])
  const total = $derived(files.reduce((sum, e) => sum + e.size, 0))
  const top = $derived([...new Set(offer?.map((e) => e.path.split('/')[0]) ?? [])])

  async function check() {
    error = null
    offer = null
    if (!looksLikeTicket(text)) {
      if (text.trim()) error = 'That is not a Sluice ticket or link. A ticket starts with sluice1.'
      return
    }
    checking = true
    try {
      offer = await inspect(text)
    } catch (e) {
      error = failure(e).message
    } finally {
      checking = false
    }
  }

  // A `sluice://` link or the website's receive page can open the app with a ticket in hand.
  function opened(ticket: string) {
    text = ticket
    check()
  }

  onMount(() => {
    takeOpenedTicket().then((ticket) => ticket && opened(ticket))
    const stop = onOpenTicket(opened)
    return () => {
      stop.then((unlisten) => unlisten())
    }
  })

  async function choose() {
    const chosen = await open({ directory: true })
    if (typeof chosen === 'string') out = chosen
  }

  async function take() {
    if (!offer) return
    error = null
    try {
      const ticket = text
      const into = out ?? undefined
      const name = top.length === 1 ? top[0] : `${top.length} items`
      const size = total
      const start = async (): Promise<number> => {
        const id = await receive(ticket, into)
        track(id, 'receive', name, size)
        // A receive resumes from what it already holds, so trying again costs only what is missing.
        retryable(id, start)
        return id
      }
      await start()
      text = ''
      offer = null
    } catch (e) {
      error = failure(e).message
    }
  }
</script>

<section class="lock" aria-labelledby="receive-title">
  <h2 id="receive-title">Receive</h2>
  <label class="field">
    <span>Paste the link or ticket you were given</span>
    <textarea
      rows="3"
      spellcheck="false"
      placeholder="https://sluicedrop.com/r#sluice1…"
      bind:value={text}
      oninput={check}
    ></textarea>
  </label>

  {#if !text && !offer}
    <p class="hint">
      The sender's Sluice shows the ticket as text and as a QR code. Nothing is saved until you
      press Receive, and every block is checked against the ticket as it arrives.
    </p>
  {/if}

  {#if checking}
    <p class="hint" aria-live="polite">Asking the sender what it offers…</p>
  {:else if offer}
    <div class="offer">
      <p class="lead">{top.length === 1 ? top[0] : `${top.length} items`}</p>
      <p class="sum">
        {files.length === 1 ? size(total) : `${files.length} files, ${size(total)}`}
      </p>
      {#if top.length > 1}
        <ul>
          {#each top.slice(0, 4) as name (name)}<li>{name}</li>{/each}
          {#if top.length > 4}<li class="more">and {top.length - 4} more</li>{/if}
        </ul>
      {/if}
      <p class="where">
        Saves to {out ?? 'your Downloads folder, in Sluice'}
        <button class="link" onclick={choose}>Change</button>
      </p>
      <button class="gate" onclick={take}>Receive</button>
    </div>
  {/if}

  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
</section>

<style>
  .lock {
    display: grid;
    align-content: start;
    gap: var(--space-2);
    min-height: 22rem;
    padding: var(--space-3);
    background: var(--stone);
    border: 1px solid var(--line);
    border-radius: var(--radius-l);
  }
  h2 {
    font-size: var(--step-2);
  }
  .field {
    display: grid;
    gap: 0.4rem;
    color: var(--mist);
    font-size: var(--step--1);
  }
  textarea {
    resize: none;
    padding: 0.6rem 0.75rem;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
    background: var(--field);
    color: var(--ink);
    font: var(--step--1) / 1.45 var(--mono);
    word-break: break-all;
  }
  .offer {
    display: grid;
    gap: var(--space-1);
    justify-items: start;
  }
  .sum {
    margin: -0.4rem 0 0;
    color: var(--mist);
    font-variant-numeric: tabular-nums;
  }
  .lead {
    margin: 0;
    font-size: var(--step-1);
    font-weight: 600;
  }
  ul {
    margin: 0;
    padding-left: 1.1rem;
    color: var(--mist);
  }
  .more {
    list-style: none;
  }
  .where {
    margin: 0;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--ink);
    text-decoration: underline;
    cursor: pointer;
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
  /* Stacked, a panel is as tall as what it holds: no empty block under the hint. */
  @media (max-width: 760px) {
    .lock {
      min-height: 0;
    }
  }
</style>
