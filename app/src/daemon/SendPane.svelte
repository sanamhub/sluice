<script lang="ts">
  import TicketCard from '../components/TicketCard.svelte'
  import { count, size } from '../lib/format'
  import { track } from '../lib/rows.svelte'
  import { entries, send, type Entry, type RootPath, type Sent } from './api'

  let { roots }: { roots: string[] } = $props()

  let root = $state('')
  let path = $state<string[]>([])
  let listed = $state<Entry[] | null>(null)
  let listError = $state<string | null>(null)
  let picked = $state<RootPath[]>([])
  let preparing = $state(false)
  let error = $state<string | null>(null)
  let ready = $state<Sent | null>(null)
  let heading = $state<HTMLHeadingElement>()

  const key = (p: RootPath) => `${p.root}\u0000${p.path}`
  const isPicked = (rel: string) => picked.some((p) => p.root === root && p.path === rel)

  async function openFolder(nextRoot: string, nextPath: string[]) {
    root = nextRoot
    path = nextPath
    listed = null
    listError = null
    try {
      listed = (await entries(root, path.join('/'))).entries
    } catch (e) {
      listError = (e as Error).message
    }
  }

  $effect(() => {
    if (roots.length > 0 && root === '') void openFolder(roots[0], [])
  })

  function toggle(entry: Entry, on: boolean) {
    const rel = [...path, entry.name].join('/')
    picked = on ? [...picked, { root, path: rel }] : picked.filter((p) => !(p.root === root && p.path === rel))
  }

  async function start() {
    preparing = true
    error = null
    try {
      const sent = await send(picked)
      track(sent.job_id, 'send', count(sent.files, 'file', 'files'), sent.bytes)
      ready = sent
      picked = []
    } catch (e) {
      error = (e as Error).message
    } finally {
      preparing = false
    }
  }

  async function again() {
    ready = null
    await openFolder(root, path)
    heading?.focus()
  }
</script>

<section class="lock" aria-labelledby="send-title">
  <h2 id="send-title" tabindex="-1" bind:this={heading}>Send</h2>

  {#if ready}
    <TicketCard
      ready={{ ticket: ready.ticket.text, link: ready.link, qr: ready.qr_svg }}
      onagain={again}
      hint="Anyone with this link or ticket can receive these files while the daemon serves them. Send it over a channel you trust."
    />
  {:else if roots.length === 0}
    <p class="hint">The daemon has no folders to send from. Start it with <code>--root FOLDER</code>.</p>
  {:else}
    <nav class="crumbs" aria-label="Folder path">
      {#if roots.length > 1}
        <select aria-label="Folder" value={root} onchange={(e) => openFolder(e.currentTarget.value, [])}>
          {#each roots as name (name)}<option value={name}>{name}</option>{/each}
        </select>
      {/if}
      {#each [root, ...path] as name, i (i)}
        {#if !(i === 0 && roots.length > 1)}
          {#if i > 0}<span aria-hidden="true">/</span>{/if}
          {#if i === path.length}
            <button type="button" aria-current="true">{name}</button>
          {:else}
            <button type="button" onclick={() => openFolder(root, path.slice(0, i))}>{name}</button>
          {/if}
        {/if}
      {/each}
    </nav>

    <ul class="entries" aria-label="Files and folders">
      {#if listError}
        <li class="empty">{listError}</li>
      {:else if listed === null}
        <li class="empty">Reading the folder…</li>
      {:else if listed.length === 0}
        <li class="empty">This folder is empty.</li>
      {:else}
        {#each listed as entry (entry.name)}
          {@const rel = [...path, entry.name].join('/')}
          <li class={entry.kind}>
            <label>
              <input type="checkbox" checked={isPicked(rel)} onchange={(e) => toggle(entry, e.currentTarget.checked)} />
              <span class="name">{entry.name}</span>
              {#if entry.kind === 'file'}<span class="size">{size(entry.size)}</span>{/if}
            </label>
            {#if entry.kind === 'folder'}
              <button class="quiet small" type="button" aria-label="Open {entry.name}" onclick={() => openFolder(root, [...path, entry.name])}>Open</button>
            {/if}
          </li>
        {/each}
      {/if}
    </ul>

    {#if picked.length > 0}
      <div class="picked">
        <h3>Sending</h3>
        <ul>
          {#each picked as p (key(p))}<li>{p.root}/{p.path}</li>{/each}
        </ul>
      </div>
    {/if}

    <div class="actions">
      <button class="gate" type="button" disabled={picked.length === 0 || preparing} onclick={start}>Send</button>
      <p class="hint" role="status">
        {preparing
          ? 'Preparing the files…'
          : picked.length === 0
            ? 'Choose files or folders above.'
            : `${count(picked.length, 'item', 'items')} chosen.`}
      </p>
    </div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  {/if}
</section>

<style>
  .lock {
    display: grid;
    align-content: start;
    gap: var(--space-2);
    padding: var(--space-3);
    background: var(--stone);
    border: 1px solid var(--line);
    border-radius: var(--radius-l);
  }
  h2 {
    font-size: var(--step-2);
  }
  h3 {
    font-size: var(--step-0);
  }
  .crumbs {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem;
    color: var(--mist);
  }
  .crumbs button {
    padding: 0.15rem 0.35rem;
    border: 0;
    border-radius: var(--radius-s);
    background: transparent;
    color: var(--water);
    cursor: pointer;
  }
  .crumbs button[aria-current] {
    color: var(--ink);
    font-weight: 600;
    cursor: default;
  }
  select {
    padding: 0.3rem 0.5rem;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
    background: var(--basin-deep);
  }
  .entries {
    display: grid;
    max-height: 20rem;
    margin: 0;
    padding: 0;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: var(--radius-m);
    list-style: none;
  }
  .entries li {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.35rem 0.7rem;
    border-bottom: 1px solid var(--line);
  }
  .entries li:last-child {
    border-bottom: 0;
  }
  .entries label {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.55rem;
    min-width: 0;
    cursor: pointer;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .folder .name {
    font-weight: 600;
  }
  .size {
    margin-left: auto;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .empty {
    color: var(--mist);
  }
  .picked ul {
    margin: 0.3rem 0 0;
    padding-left: 1.1rem;
    font-family: var(--mono);
    font-size: var(--step--1);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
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
  .small {
    min-height: 1.9rem;
    padding: 0 0.6rem;
    font-size: var(--step--1);
  }
</style>
