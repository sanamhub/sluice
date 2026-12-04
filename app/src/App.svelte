<script lang="ts">
  import SendPanel from './components/SendPanel.svelte'
  import ReceivePanel from './components/ReceivePanel.svelte'
  import TransferList from './components/TransferList.svelte'
  import SettingsDialog from './components/SettingsDialog.svelte'
  import DevicesDialog from './components/DevicesDialog.svelte'
  import { revealItemInDir } from '@tauri-apps/plugin-opener'
  import { cancel } from './lib/api'
  import { listenOnce } from './lib/transfers.svelte'

  listenOnce()
  let settingsOpen = $state(false)
  let devicesOpen = $state(false)
</script>

<header class="bar">
  <h1 class="brand">
    <svg viewBox="0 0 64 64" width="26" height="26" aria-hidden="true">
      <path fill="var(--mist)" d="M10 16Q10 11 14.5 13.5L29 28Q32 32 29 36L14.5 50.5Q10 53 10 48Z" />
      <path fill="var(--water)" d="M54 16Q54 11 49.5 13.5L35 28Q32 32 35 36L49.5 50.5Q54 53 54 48Z" />
    </svg>
    <span>Sluice</span>
  </h1>
  <nav>
    <button class="quiet" onclick={() => (devicesOpen = true)}>My devices</button>
    <button class="quiet" onclick={() => (settingsOpen = true)}>Settings</button>
  </nav>
</header>

<main>
  <div class="locks">
    <SendPanel />
    <ReceivePanel />
  </div>
  <TransferList oncancel={(row) => cancel(Number(row.id))} onreveal={(row) => row.path && revealItemInDir(row.path)} />
</main>

{#if devicesOpen}
  <DevicesDialog onclose={() => (devicesOpen = false)} />
{/if}

{#if settingsOpen}
  <SettingsDialog onclose={() => (settingsOpen = false)} />
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0.7rem var(--space-3);
    border-bottom: 1px solid var(--line);
  }
  nav {
    display: flex;
    gap: var(--space-1);
  }
  .brand {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 0.6rem;
    font-weight: 700;
    font-stretch: var(--wide);
    font-size: var(--step-1);
  }
  main {
    display: grid;
    gap: var(--space-3);
    padding: var(--space-3);
    max-width: 72rem;
    margin: 0 auto;
  }
  .locks {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
  }
  @media (max-width: 760px) {
    .locks {
      grid-template-columns: 1fr;
    }
  }
</style>
