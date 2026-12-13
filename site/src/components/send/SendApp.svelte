<script lang="ts">
  // The send screen. One basin takes files or a folder; the engine checks every byte, makes a
  // ticket, and serves the files from this tab through the website's relay until the person on the
  // other side has all of them. The link it shows opens the receive page, which offers the app, the
  // command, or a receive in their own browser.
  import { onMount } from "svelte";
  import { renderSVG } from "uqr";
  import { fromDrop, fromInput, merge, total } from "../../lib/pick";
  import { takeShared } from "../../lib/inbox";
  import {
    engine,
    message,
    rate,
    size,
    supported,
    type Entry,
    type SendProgress,
    type SendSession,
  } from "../../lib/sluice";
  import { relayForPage, TAB_SEND_CAP_BYTES } from "../../data/relay";
  import "../../styles/transfer.css";

  type Stage = "pick" | "hashing" | "ready" | "sending" | "done" | "failed";

  let { appHref }: { appHref: string } = $props();

  let entries = $state<Entry[]>([]);
  let stage = $state<Stage>("pick");
  let progress = $state<SendProgress>({ phase: "hashing", bytesDone: 0, bytesTotal: 0, receivers: 0 });
  let failure = $state("");
  let over = $state(false);
  let session = $state<SendSession | undefined>();
  let relay = $state<string | undefined>();
  let ready = $state(false);
  let started = 0;
  let copied = $state("");

  const bytes = $derived(total(entries));
  const tooBig = $derived(bytes > TAB_SEND_CAP_BYTES);
  const link = $derived(session ? `${location.origin}/r#${session.ticket}` : "");
  const qr = $derived(link ? renderSVG(link, { ecc: "M", border: 2 }) : "");
  const percent = $derived(
    progress.bytesTotal > 0 ? Math.min(100, Math.floor((progress.bytesDone / progress.bytesTotal) * 100)) : 0,
  );
  const speed = $derived(stage === "sending" ? rate(progress.bytesDone, performance.now() - started) : "");

  let filesInput: HTMLInputElement;
  let folderInput: HTMLInputElement;

  onMount(async () => {
    relay = relayForPage(location);
    ready = true;
    if (new URLSearchParams(location.search).has("shared")) {
      entries = merge(entries, await takeShared());
      history.replaceState(null, "", location.pathname);
    }
  });

  function add(added: Entry[]) {
    entries = merge(entries, added.filter((entry) => entry.file.size >= 0));
  }

  async function dropped(event: DragEvent) {
    event.preventDefault();
    over = false;
    if (stage !== "pick" || !event.dataTransfer) return;
    add(await fromDrop(event.dataTransfer));
  }

  function picked(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    if (input.files) add(fromInput(input.files));
    input.value = "";
  }

  function remove(path: string) {
    entries = entries.filter((entry) => entry.path !== path);
  }

  async function start() {
    if (!relay || entries.length === 0 || tooBig) return;
    failure = "";
    stage = "hashing";
    progress = { phase: "hashing", bytesDone: 0, bytesTotal: bytes, receivers: 0 };
    try {
      const module = await engine();
      session = await module.send(relay, $state.snapshot(entries) as Entry[], (event) => {
        progress = event;
        if (event.phase === "sending" && stage !== "sending") {
          stage = "sending";
          started = performance.now();
        }
      });
      stage = "ready";
      await session.done();
      stage = "done";
    } catch (error) {
      if (stage === "pick") return;
      failure = message(error);
      stage = "failed";
    }
  }

  async function stop() {
    const current = session;
    session = undefined;
    stage = "pick";
    await current?.close();
  }

  async function again() {
    await stop();
    entries = [];
  }

  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = `${what} copied`;
    } catch {
      copied = "Copy failed. Select the text and copy it.";
    }
    setTimeout(() => (copied = ""), 2000);
  }

  // Leaving the page ends the send, so the browser asks first while one is running.
  function beforeunload(event: BeforeUnloadEvent) {
    if (stage === "hashing" || stage === "ready" || stage === "sending") event.preventDefault();
  }
</script>

<svelte:window onbeforeunload={beforeunload} />

<div class="transfer">
  {#if !ready}
    <p class="note">Loading the send screen…</p>
  {:else if !supported()}
    <div class="panel">
      <p>This browser cannot run Sluice. A current Chrome, Edge, Firefox or Safari can, and so can the app.</p>
      <a class="button primary" href={appHref}>Get the app</a>
    </div>
  {:else if !relay}
    <div class="panel">
      <p>
        Sending from a browser needs the website's relay, and it is not running yet. The app sends any
        size, straight from your computer.
      </p>
      <a class="button primary" href={appHref}>Get the app</a>
    </div>
  {:else if stage === "pick"}
    <div
      class="basin"
      class:over
      role="region"
      aria-label="Files to send"
      ondragenter={(event) => {
        event.preventDefault();
        over = true;
      }}
      ondragover={(event) => event.preventDefault()}
      ondragleave={() => (over = false)}
      ondrop={dropped}
    >
      {#if entries.length === 0}
        <p class="basin-title">Drop files or a folder here</p>
        <p class="note">Nothing leaves this tab until you make a link.</p>
      {:else}
        <ul class="files" aria-label="Chosen files">
          {#each entries.slice(0, 8) as entry (entry.path)}
            <li>
              <span class="path">{entry.path}</span>
              <span class="size">{size(entry.file.size)}</span>
              <button class="remove" type="button" onclick={() => remove(entry.path)} aria-label={`Remove ${entry.path}`}>×</button>
            </li>
          {/each}
          {#if entries.length > 8}
            <li class="more">and {entries.length - 8} more</li>
          {/if}
        </ul>
        <p class="sum">{entries.length} {entries.length === 1 ? "file" : "files"}, {size(bytes)}</p>
      {/if}
      <div class="pickers">
        <button class="button" type="button" onclick={() => filesInput.click()}>Choose files</button>
        <button class="button" type="button" onclick={() => folderInput.click()}>Choose a folder</button>
      </div>
      <input bind:this={filesInput} type="file" multiple hidden onchange={picked} />
      <input bind:this={folderInput} type="file" webkitdirectory hidden onchange={picked} />
    </div>

    {#if tooBig}
      <p class="warn" role="alert">
        A browser tab sends up to {size(TAB_SEND_CAP_BYTES)} at once. For
        {size(bytes)}, <a href={appHref}>the app</a> sends straight from your computer with no limit.
      </p>
    {/if}

    <div class="go">
      <button class="button primary" type="button" disabled={entries.length === 0 || tooBig} onclick={start}>
        Make a link
      </button>
      {#if entries.length > 0}
        <button class="button" type="button" onclick={() => (entries = [])}>Clear</button>
      {/if}
    </div>
  {:else if stage === "hashing"}
    <div class="panel" aria-live="polite">
      <p class="state">Checking {entries.length} {entries.length === 1 ? "file" : "files"}</p>
      <div class="channel" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={percent} aria-label="Checking the files">
        <span style:inline-size={`${percent}%`}></span>
      </div>
      <p class="note">{size(progress.bytesDone)} of {size(progress.bytesTotal)}. Each block gets a fingerprint, so the other side can check it.</p>
    </div>
  {:else if stage === "ready" || stage === "sending"}
    <div class="share">
      <div class="share-main">
        <label class="field">
          <span>Send them this link</span>
          <input type="text" readonly value={link} onfocus={(event) => event.currentTarget.select()} />
        </label>
        <div class="go">
          <button class="button primary" type="button" onclick={() => copy(link, "Link")}>Copy the link</button>
          <button class="button" type="button" onclick={() => copy(session?.ticket ?? "", "Ticket")}>Copy the ticket</button>
        </div>
        <p class="visually-hidden" role="status">{copied}</p>
        {#if copied}<p class="note" aria-hidden="true">{copied}</p>{/if}

        <div aria-live="polite">
          {#if stage === "ready"}
            <p class="state waiting">Waiting for them to open it</p>
          {:else}
            <p class="state">Sending, {percent}%{speed ? `, ${speed}` : ""}</p>
            <div class="channel" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={percent} aria-label="Sending">
              <span style:inline-size={`${percent}%`}></span>
            </div>
          {/if}
        </div>
        <p class="note">
          Keep this tab open until it arrives. The files go from here through the relay, encrypted, and
          the relay cannot read them.
        </p>
        <button class="button" type="button" onclick={stop}>Stop sharing</button>
      </div>
      <figure class="qr">
        {@html qr}
        <figcaption>Or scan it on a phone</figcaption>
      </figure>
    </div>
  {:else if stage === "done"}
    <div class="panel" aria-live="polite">
      <p class="state delivered">Delivered</p>
      <p>{entries.length} {entries.length === 1 ? "file" : "files"}, {size(bytes)}. Their side checked every block against the link before saving it.</p>
      {#if session?.keyExchange}<p class="note">Key exchange: {session.keyExchange}, post-quantum hybrid.</p>{/if}
      <button class="button primary" type="button" onclick={again}>Send something else</button>
    </div>
  {:else}
    <div class="panel" role="alert">
      <p>{failure}</p>
      <div class="go">
        <button class="button primary" type="button" onclick={start}>Try again</button>
        <button class="button" type="button" onclick={() => (stage = "pick")}>Change the files</button>
      </div>
    </div>
  {/if}
</div>
