<script lang="ts">
  /** A send that is ready: its ticket, the link that opens it, and a QR code of the link. */
  interface Ready {
    ticket: string
    link: string
    qr: string
  }

  const APP_HINT =
    'The link opens Sluice on their computer, or shows them how to get it. A phone can scan the ' +
    'code. The files stay on this computer until they take them, so keep Sluice running; closing ' +
    'the window keeps it in the tray.'

  let {
    ready,
    onagain,
    hint = APP_HINT,
  }: { ready: Ready; onagain: () => void; hint?: string } = $props()
  let copied = $state<'link' | 'ticket' | null>(null)

  async function copy(what: 'link' | 'ticket') {
    await navigator.clipboard.writeText(what === 'link' ? ready.link : ready.ticket)
    copied = what
    setTimeout(() => (copied = null), 2000)
  }
</script>

<div class="card">
  <div class="qr" role="img" aria-label="QR code of the link">{@html ready.qr}</div>
  <div class="detail">
    <p class="lead">Ready. Send this link to the person receiving.</p>
    <p class="ticket" title={ready.link}>{ready.link}</p>
    <div class="actions">
      <button class="gate" onclick={() => copy('link')}>{copied === 'link' ? 'Link copied' : 'Copy link'}</button>
      <button class="quiet" onclick={() => copy('ticket')}>{copied === 'ticket' ? 'Ticket copied' : 'Copy ticket only'}</button>
    </div>
    <p class="hint">{hint}</p>
    <button class="again" onclick={onagain}>Send something else</button>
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
  /* Starting over is a step back, not one of the actions for this send. */
  .again {
    justify-self: start;
    padding: 0.2rem 0;
    border: 0;
    background: none;
    color: var(--water-deep);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 0.2em;
    cursor: pointer;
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
