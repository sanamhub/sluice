<script lang="ts">
  import { count, looksLikeTicket, size, ticketIn } from '../lib/format'
  import { track } from '../lib/rows.svelte'
  import { inspect, receive, type Offer } from './api'

  let { roots }: { roots: string[] } = $props()

  let text = $state('')
  let checking = $state(false)
  let offer = $state<Offer | null>(null)
  let ticket = $state('')
  let into = $state('')
  let error = $state<string | null>(null)
  let go = $state<HTMLButtonElement>()

  $effect(() => {
    if (into === '' && roots.length > 0) into = roots[0]
  })

  const summary = $derived.by(() => {
    if (!offer) return ''
    const parts = [count(Number(offer.files), 'file', 'files')]
    if (Number(offer.folders)) parts.push(count(Number(offer.folders), 'folder', 'folders'))
    return `${parts.join(' in ')}, ${size(Number(offer.bytes))}`
  })

  async function check(event: SubmitEvent) {
    event.preventDefault()
    error = null
    offer = null
    if (!looksLikeTicket(text)) {
      error = text.trim() ? 'That is not a Sluice ticket or link. A ticket starts with sluice1.' : 'Paste a ticket first.'
      return
    }
    checking = true
    try {
      ticket = ticketIn(text)
      offer = await inspect(ticket)
      queueMicrotask(() => go?.focus())
    } catch (e) {
      error = (e as Error).message
    } finally {
      checking = false
    }
  }

  async function take() {
    error = null
    try {
      const started = await receive(ticket, into)
      track(started.job_id, 'receive', `into ${into}`, Number(offer?.bytes ?? 0))
      text = ''
      offer = null
    } catch (e) {
      error = (e as Error).message
    }
  }
</script>

<section class="lock" aria-labelledby="receive-title">
  <h2 id="receive-title">Receive</h2>
  <form onsubmit={check} autocomplete="off">
    <label for="ticket">Ticket or link</label>
    <textarea id="ticket" rows="3" spellcheck="false" placeholder="Paste a ticket or a link" bind:value={text}></textarea>
    <button class="quiet" type="submit" disabled={checking}>{checking ? 'Asking the sender…' : 'Look inside'}</button>
  </form>

  {#if offer}
    <div class="offer">
      <p class="size">{summary}</p>
      <p class="untrusted-label">Names the sender chose</p>
      <ul class="untrusted">
        {#each offer.names as name, i (i)}<li>{name.text}</li>{/each}
        {#if Number(offer.more_names)}<li>and {offer.more_names} more</li>{/if}
      </ul>
      <label for="into">Save into</label>
      <select id="into" bind:value={into}>
        {#each roots as name (name)}<option value={name}>{name}</option>{/each}
      </select>
      <div>
        <button class="gate" type="button" bind:this={go} onclick={take}>Receive</button>
      </div>
    </div>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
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
  form,
  .offer {
    display: grid;
    gap: 0.5rem;
  }
  form button {
    justify-self: start;
  }
  label {
    font-weight: 600;
  }
  textarea,
  select {
    padding: 0.55rem 0.7rem;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-s);
    background: var(--basin-deep);
  }
  textarea {
    resize: vertical;
    font-family: var(--mono);
    font-size: var(--step--1);
  }
  .size {
    margin: 0;
    font-size: var(--step-1);
    font-weight: 600;
  }
  /* What a sender named is shown as data, set apart from the page's own words. */
  .untrusted-label {
    margin: 0;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .untrusted {
    margin: 0;
    padding: 0.5rem 0.7rem 0.5rem 1.6rem;
    border-left: 2px solid var(--line-strong);
    background: var(--basin-deep);
    font-family: var(--mono);
    font-size: var(--step--1);
    overflow-wrap: anywhere;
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
