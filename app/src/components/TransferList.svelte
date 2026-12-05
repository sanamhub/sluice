<script lang="ts">
  import { size } from '../lib/format'
  import { rows, spoken, type Row } from '../lib/rows.svelte'

  // The engine behind the list: the app's, which can open a folder, or a daemon's, which cannot.
  let {
    oncancel,
    onreveal,
  }: { oncancel: (row: Row) => void; onreveal?: (row: Row) => void } = $props()

  const share = (row: Row) => (row.total > 0 ? Math.min(1, row.bytes / row.total) : 0)

  function status(row: Row) {
    if (row.phase === 'done' && row.direction === 'receive') {
      return `${row.note}, ${size(row.total)} in ${Math.max(1, Math.round(row.seconds))} s`
    }
    if (row.phase === 'moving' && row.total > 0) {
      const route = row.route === 'relayed' ? 'through a relay' : row.route === 'direct' ? 'direct connection' : ''
      const rate = row.rate > 0 ? `${size(row.rate)}/s` : ''
      return [`${size(row.bytes)} of ${size(row.total)}`, rate, route].filter(Boolean).join(', ')
    }
    return row.note
  }
</script>

<section aria-labelledby="moving-title" class="list">
  <h2 id="moving-title">Transfers</h2>
  {#if rows.length === 0}
    <p class="empty">Nothing yet. What you send and receive shows here, with how it is going.</p>
  {:else}
    <ul>
      {#each rows as row (row.id)}
        <li class={row.phase}>
          <div class="level" style:--level={share(row)} aria-hidden="true"></div>
          <div class="text">
            <span class="name">
              <span class="direction">{row.direction === 'send' ? 'Sending' : 'Receiving'}</span>
              {row.name}
            </span>
            <span class="status">{status(row)}</span>
          </div>
          <div class="actions">
            {#if row.phase === 'done' && row.path && onreveal}
              <button class="quiet" onclick={() => onreveal(row)} aria-label="Show {row.name} in its folder">Show in folder</button>
            {:else if row.phase === 'failed' && row.retry}
              <button class="quiet" onclick={() => row.retry?.()} aria-label="Try again: {row.name}">Try again</button>
            {:else if row.phase === 'waiting' || row.phase === 'moving'}
              <button class="quiet" onclick={() => oncancel(row)} aria-label="Stop {row.name}">Stop</button>
            {/if}
          </div>
          <progress class="sr" max="1" value={share(row)}>{Math.round(share(row) * 100)}%</progress>
        </li>
      {/each}
    </ul>
  {/if}
  <!-- A transfer's start and end are said once; its numbers changing are not. -->
  <p class="sr" role="status" aria-live="polite">{spoken.text}</p>
</section>

<style>
  .list {
    display: grid;
    gap: var(--space-1);
  }
  h2 {
    font-size: var(--step-1);
  }
  .empty {
    margin: 0;
    color: var(--mist);
  }
  ul {
    display: grid;
    gap: 0.5rem;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0.75rem 1rem;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-m);
    background: var(--stone);
  }
  /* The water level of a lock filling: the row fills from the left as bytes arrive. */
  .level {
    position: absolute;
    inset: 0 auto 0 0;
    width: calc(var(--level) * 100%);
    background: var(--water-soft);
    border-right: 2px solid var(--water);
    transition: width 400ms ease-out;
  }
  .done .level {
    background: var(--brass-soft);
    border-right-color: transparent;
  }
  .failed .level,
  .cancelled .level {
    background: transparent;
    border-right-color: transparent;
  }
  .text {
    position: relative;
    display: grid;
    flex: 1;
    min-width: 0;
  }
  .name {
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .direction {
    color: var(--mist);
    font-weight: 400;
  }
  .status {
    color: var(--mist);
    font-size: var(--step--1);
  }
  .failed .status {
    color: var(--danger);
  }
  .actions {
    position: relative;
  }
</style>
