<script lang="ts">
  import { revealItemInDir } from '@tauri-apps/plugin-opener'
  import { cancel, size } from '../lib/api'
  import { rows, type Row } from '../lib/transfers.svelte'

  const share = (row: Row) => (row.total > 0 ? Math.min(1, row.bytes / row.total) : 0)

  function status(row: Row) {
    if (row.phase === 'done' && row.direction === 'receive') {
      return `${row.note}, ${size(row.total)} in ${Math.max(1, Math.round(row.seconds))} s`
    }
    if (row.phase === 'moving' && row.total > 0) {
      const route = row.route === 'relayed' ? 'through a relay' : row.route === 'direct' ? 'direct connection' : ''
      return `${size(row.bytes)} of ${size(row.total)}${route ? `, ${route}` : ''}`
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
            <span class="status" aria-live="polite">{status(row)}</span>
          </div>
          <div class="actions">
            {#if row.phase === 'done' && row.path}
              <button class="quiet" onclick={() => revealItemInDir(row.path!)}>Show in folder</button>
            {:else if row.phase === 'waiting' || row.phase === 'moving'}
              <button class="quiet" onclick={() => cancel(row.id)}>Stop</button>
            {/if}
          </div>
          <progress class="sr" max="1" value={share(row)}>{Math.round(share(row) * 100)}%</progress>
        </li>
      {/each}
    </ul>
  {/if}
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
