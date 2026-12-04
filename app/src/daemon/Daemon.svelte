<script lang="ts">
  import { onMount } from 'svelte'
  import TransferList from '../components/TransferList.svelte'
  import { KEY, cancel, roots as listRoots, version, watch } from './api'
  import { apply, load } from './jobs'
  import ReceivePane from './ReceivePane.svelte'
  import SendPane from './SendPane.svelte'

  let status = $state(KEY ? 'Connecting to the daemon' : 'Not connected')
  let up = $state(false)
  let ready = $state(false)
  let roots = $state<string[]>([])

  // The page follows the system's theme until someone picks one, and remembers that pick here.
  let theme = $state<'light' | 'dark' | null>(null)
  function applyTheme() {
    document.documentElement.style.colorScheme = theme ?? ''
  }
  function toggleTheme() {
    const dark = theme ? theme === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches
    theme = dark ? 'light' : 'dark'
    applyTheme()
    try {
      localStorage.setItem('sluice-theme', theme)
    } catch {
      // Storage is blocked: the pick lasts until the tab closes.
    }
  }

  onMount(() => {
    try {
      const saved = localStorage.getItem('sluice-theme')
      if (saved === 'light' || saved === 'dark') theme = saved
    } catch {
      // No storage: follow the system.
    }
    applyTheme()
    if (!KEY) return
    void (async () => {
      let label = ''
      try {
        label = `Sluice ${(await version()).version}`
        status = label
        up = true
        roots = (await listRoots()).roots.map((r) => r.name)
        await load()
        ready = true
      } catch (e) {
        status = (e as Error).message
        return
      }
      void watch(apply, (connected) => {
        up = connected
        status = connected ? label : 'Lost the daemon, trying again'
        // What happened while the stream was down is read from the jobs.
        if (connected) void load().catch(() => {})
      })
    })()
  })
</script>

<header class="bar">
  <h1 class="brand">
    <svg viewBox="0 0 64 64" width="26" height="26" aria-hidden="true">
      <path fill="var(--mist)" d="M10 16Q10 11 14.5 13.5L29 28Q32 32 29 36L14.5 50.5Q10 53 10 48Z" />
      <path fill="var(--water)" d="M54 16Q54 11 49.5 13.5L35 28Q32 32 35 36L49.5 50.5Q54 53 54 48Z" />
    </svg>
    <span>Sluice</span>
  </h1>
  <p class="daemon" class:up role="status">{status}</p>
  <button class="quiet theme" type="button" onclick={toggleTheme} aria-label="Switch between light and dark">
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
      <path fill="currentColor" d="M12 3a9 9 0 1 0 9 9 7 7 0 0 1-9-9Z" />
    </svg>
  </button>
</header>

<main>
  {#if !KEY}
    <section class="locked">
      <h2>Open this page from Sluice</h2>
      <p>
        This page drives the Sluice daemon on this computer, and it needs the key the daemon hands out.
        Run this, and Sluice opens the page with the key:
      </p>
      <pre><code>sluice ui</code></pre>
    </section>
  {:else if ready}
    <div class="locks">
      <SendPane {roots} />
      <ReceivePane {roots} />
    </div>
    <TransferList oncancel={(row) => void cancel(row.id).catch(() => {})} />
  {/if}
</main>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0.7rem var(--space-3);
    border-bottom: 1px solid var(--line);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin: 0;
    font-size: var(--step-1);
    font-weight: 700;
  }
  /* Whether the daemon answers: water when it does, mist when it does not. */
  .daemon {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    margin: 0 0 0 auto;
    color: var(--mist);
    font-size: var(--step--1);
  }
  .daemon::before {
    content: '';
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 50%;
    background: var(--line-strong);
  }
  .daemon.up::before {
    background: var(--water);
  }
  .theme {
    padding: 0 0.6rem;
  }
  main {
    display: grid;
    gap: var(--space-3);
    max-width: 72rem;
    margin: 0 auto;
    padding: var(--space-3);
  }
  .locks {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
  }
  .locked {
    max-width: 36rem;
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-l);
    background: var(--stone);
  }
  .locked pre {
    padding: 0.7rem 0.9rem;
    border-radius: var(--radius-s);
    background: var(--basin-deep);
    font-family: var(--mono);
  }
  @media (max-width: 760px) {
    .locks {
      grid-template-columns: 1fr;
    }
  }
</style>
