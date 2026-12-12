//! The text under each command's help: examples a reader can copy, and for `sluice --help` the
//! environment variables and the exit codes. The flags themselves are described where clap reads
//! them; this is only what a list of flags cannot show.

/// Under `sluice -h`.
pub const SLUICE: &str = "\
Examples:
  sluice send report.pdf        Print a ticket and serve until one download
  sluice inspect <TICKET>       See what a ticket offers before taking it
  sluice recv <TICKET>          Receive into the current folder

`sluice <COMMAND> --help` has examples for each command.";

/// Under `sluice --help`: the examples, then what a script needs to know.
pub const SLUICE_LONG: &str = "\
Examples:
  sluice send report.pdf        Print a ticket and serve until one download
  sluice inspect <TICKET>       See what a ticket offers before taking it
  sluice recv <TICKET>          Receive into the current folder

Environment:
  SLUICE_HOME      The folder that holds the identity and the store. Without it, a folder under
                   the platform's data folder
  NO_COLOR         Set to anything but the empty string, turns colour off, even with --color always
  RUST_LOG         The level of the daemon's log lines on stderr, `info` by default
  RUST_BACKTRACE   Set to 1, shows where an internal error happened

Exit codes:
  0 success, 2 a bad command line, 3 network, 4 verify, 5 storage, 6 policy, 70 a bug in sluice,
  130 cancelled, such as by Ctrl+C. `doctor` and `receipt verify` give a code for a failed check.";

pub const ID: &str = "\
Examples:
  sluice id                     Print this machine's endpoint id
  sluice id --json              The same, as {\"endpoint_id\": ...}
  sluice id --rotate --yes      Replace the identity without asking";

pub const COMPLETIONS: &str = "\
Examples:
  sluice completions bash > ~/.local/share/bash-completion/completions/sluice
  sluice completions zsh > ~/.zfunc/_sluice
  sluice completions powershell >> $PROFILE";

pub const SEND: &str = "Examples:
  sluice send report.pdf                     One file, until one complete download
  sluice send photos/ notes.txt              Several paths in one ticket
  tar c logs | sluice send -                 Standard input as one blob
  sluice send big.iso --keep 3 --expires 7d  Three receivers, for up to 7 days
  sluice send report.pdf --qr                Also draw the ticket as a QR code

The ticket goes to stdout and progress to stderr, so `sluice send f > ticket.txt` keeps only the
ticket. Ctrl+C stops serving: with --keep that is the usual end and exits 0, and without it the
send did not finish and exits 130.";

pub const RECV: &str = "Examples:
  sluice recv <TICKET>                       Into the current folder
  sluice recv <TICKET> --out ~/Downloads     Into another folder
  sluice recv <TICKET> --out - > file        A single file to stdout
  sluice recv <TICKET> --include 'photos/**' Only the entries under photos/
  sluice recv <TICKET> --delta-from old.iso  Fetch only the parts that changed

An interrupted receive keeps its partial store beside the output, and the same command continues
it.";

pub const INSPECT: &str = "\
Examples:
  sluice inspect <TICKET>                 The size and the first 50 names
  sluice inspect <TICKET> --all --json    Every entry, as one JSON object";

pub const MOUNT: &str = "\
Examples:
  sluice mount <TICKET> ./mnt             Ctrl+C unmounts";

pub const RECEIPT: &str = "\
Examples:
  sluice recv <TICKET> --receipt report.receipt
  sluice receipt verify report.receipt --file report.pdf";

pub const DOCTOR: &str = "\
Examples:
  sluice doctor                           Local checks only
  sluice doctor --network --relay <URL>   Also the relay, NAT and port mapping";

pub const DAEMON: &str = "\
Examples:
  sluice daemon --root ~/Shared --inbox ~/Shared/inbox
  sluice daemon --root ~/Shared --ui      Also serve the page for `sluice ui`
  sluice daemon status
  sluice daemon status --remote nas       The daemon this device paired with as nas";

pub const PAIR: &str = "\
Examples:
  sluice pair --name phone                On the daemon's machine: print a pairing ticket
  sluice pair --grant control --name laptop
  sluice pair --redeem <TICKET> --name desk
  sluice pair --list";

pub const DEVICES: &str = "\
Examples:
  sluice devices list
  sluice devices revoke phone
  sluice devices list --remote nas        The devices of the daemon this device calls nas";

pub const DELIVER: &str = "\
Examples:
  sluice deliver desk report.pdf          Into the inbox of the daemon this device calls desk";

pub const MCP: &str = "\
Examples:
  sluice mcp --root ~/Shared              The command an MCP client is configured to run";

pub const UI: &str = "\
Examples:
  sluice daemon --root ~/Shared --ui &
  sluice ui";
