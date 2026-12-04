<script lang="ts">
  import type { Ready } from '../lib/api'

  let { ready, onagain }: { ready: Ready; onagain: () => void } = $props()
  let copied = $state(false)

  async function copy() {
    await navigator.clipboard.writeText(ready.ticket)
    copied = true
    setTimeout(() => (copied = false), 2000)
  }
</script>

<div class="card">
  <div class="qr">{@html ready.qr}</div>
  <div class="detail">
    <p class="lead">Ready. Give this ticket to the person receiving.</p>
    <p class="ticket" title={ready.ticket}>{ready.ticket}</p>
    <div class="actions">
      <button class="gate" onclick={copy}>{copied ? 'Ticket copied' : 'Copy ticket'}</button>
      <button class="quiet" onclick={onagain}>Send something else</button>
    </div>
    <p class="hint">
      They paste it into Sluice, or run <code>sluice recv</code>. The file stays on this computer
      until they take it, so keep Sluice open.
    </p>
  </div>
</div>

<style>
  .card {
    display: grid;
    grid-template-columns: 9.5rem 1fr;
    gap: var(--space-3);
    align-items: start;
    width: 100%;
    text-align: left;
  }
  .qr {
    padding: 0.5rem;
    border-radius: var(--radius-m);
    background: #ffffff;
    color: #0d2229;
  }
  .qr :global(svg) {
    display: block;
    width: 100%;
    height: auto;
  }
  .detail {
    display: grid;
    gap: var(--space-1);
    min-width: 0;
  }
  .lead {
    margin: 0;
    font-weight: 600;
  }
  .ticket {
    margin: 0;
    padding: 0.5rem 0.7rem;
    border: 1px solid var(--line);
    border-radius: var(--radius-s);
    background: var(--basin-deep);
    font: var(--step--1) / 1.4 var(--mono);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    user-select: all;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
  .hint {
    margin: 0;
    color: var(--mist);
    font-size: var(--step--1);
  }
  code {
    font-family: var(--mono);
  }
  @media (max-width: 760px) {
    .card {
      grid-template-columns: 1fr;
      justify-items: center;
    }
    .qr {
      width: 10rem;
    }
  }
</style>
