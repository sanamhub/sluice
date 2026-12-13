<script lang="ts">
  // Receiving in this tab, for someone with nothing installed. The engine reads the ticket from the
  // link, asks the sender what the share holds, shows it, and only then fetches, checking every
  // window against the ticket before it is written.
  import { onMount } from "svelte";
  import { engine, message, rate, size, supported, type Summary } from "../../lib/sluice";
  import { canPickFolder, pickFolder, privateOrMemory, type Target } from "../../lib/save";
  import "../../styles/transfer.css";

  type Stage = "idle" | "asking" | "confirm" | "receiving" | "done" | "failed";

  // The ticket is in the page's fragment, which never reaches a server.
  let ticket = "";

  let stage = $state<Stage>("idle");
  let summary = $state<Summary | undefined>();
  let failure = $state("");
  let done = $state(0);
  let keyExchange = $state("");
  let current = $state("");
  let links = $state<{ path: string; url: string }[]>([]);
  let kind = $state<Target["kind"] | undefined>();
  let available = $state(false);
  let started = 0;
  let decide: ((go: boolean) => void) | undefined;
  let abort: AbortController | undefined;

  const percent = $derived(summary && summary.bytesTotal > 0 ? Math.floor((done / summary.bytesTotal) * 100) : 0);
  const speed = $derived(rate(done, performance.now() - started));

  onMount(() => {
    ticket = decodeURIComponent(location.hash.slice(1)).trim();
    available = supported() && /^sluice1[0-9a-z]{20,}$/i.test(ticket);
  });

  async function begin() {
    stage = "asking";
    failure = "";
    links = [];
    abort = new AbortController();
    let target: Target | undefined;
    try {
      const module = await engine();
      const result = await module.receive(
        ticket,
        null,
        async (found) => {
          summary = found;
          stage = "confirm";
          const go = await new Promise<boolean>((resolve) => (decide = resolve));
          if (!go) return false;
          target = canPickFolder() ? await pickFolder() : await privateOrMemory(found.bytesTotal);
          kind = target.kind;
          stage = "receiving";
          started = performance.now();
          return true;
        },
        (entry) => target!.open(entry.path, entry.size),
        (event) => {
          done = event.bytesDone;
          current = event.file;
        },
        abort.signal,
      );
      if (stage !== "receiving") {
        stage = "idle";
        return;
      }
      done = result.bytes;
      keyExchange = result.keyExchange;
      links = target ? await target.saved() : [];
      stage = "done";
    } catch (error) {
      if (abort?.signal.aborted) {
        stage = "idle";
        return;
      }
      failure = message(error);
      stage = "failed";
    }
  }

  function cancel() {
    decide?.(false);
    abort?.abort();
  }
</script>

{#if available}
  <section class="tab-receive transfer" aria-labelledby="tab-receive-title">
    <h2 id="tab-receive-title">Or receive in this browser</h2>
    {#if stage === "idle"}
      <p class="note">No install. The files come to this tab and are checked against the link as they arrive.</p>
      <button class="button" type="button" onclick={begin}>Receive here</button>
    {:else if stage === "asking"}
      <p aria-live="polite">Asking the sender what they shared…</p>
      <button class="button" type="button" onclick={cancel}>Cancel</button>
    {:else if stage === "confirm" && summary}
      <p>{summary.files} {summary.files === 1 ? "file" : "files"}, {size(summary.bytesTotal)}:</p>
      <ul class="files">
        {#each summary.entries.slice(0, 8) as entry (entry.path)}
          <li><span class="path">{entry.path}</span><span class="size">{size(entry.size)}</span></li>
        {/each}
        {#if summary.entries.length > 8}<li class="note">and {summary.entries.length - 8} more</li>{/if}
      </ul>
      <div class="go">
        <button class="button primary" type="button" onclick={() => decide?.(true)}>
          {canPickFolder() ? "Choose where to save" : "Receive"}
        </button>
        <button class="button" type="button" onclick={cancel}>Cancel</button>
      </div>
    {:else if stage === "receiving" && summary}
      <div aria-live="polite">
        <p>Receiving, {percent}%{speed ? `, ${speed}` : ""}</p>
        <div class="channel" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={percent} aria-label="Receiving">
          <span style:inline-size={`${percent}%`}></span>
        </div>
        <p class="note path">{current}</p>
      </div>
      <button class="button" type="button" onclick={cancel}>Stop</button>
    {:else if stage === "done"}
      <p class="delivered" aria-live="polite">Received {summary?.files ?? 0} {summary?.files === 1 ? "file" : "files"}, every block checked.</p>
      {#if keyExchange}<p class="note">Key exchange: {keyExchange}, post-quantum hybrid.</p>{/if}
      {#if kind === "folder"}
        <p class="note">They are in the folder you chose.</p>
      {:else}
        <ul class="files">
          {#each links as file (file.path)}
            <li><a href={file.url} download={file.path.split("/").pop()}>Save {file.path}</a></li>
          {/each}
        </ul>
      {/if}
    {:else}
      <p role="alert">{failure}</p>
      <button class="button" type="button" onclick={begin}>Try again</button>
    {/if}
  </section>
{/if}

<style>
  .tab-receive {
    display: grid;
    gap: var(--space-2);
    justify-items: start;
    margin-block-start: var(--space-4);
    padding-block-start: var(--space-3);
    border-block-start: 1px solid var(--line);
  }
  h2 {
    margin: 0;
    font-size: var(--step-1);
    font-stretch: var(--wide);
  }
  p {
    margin: 0;
  }
</style>
