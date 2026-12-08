//! `sluice send <file>`: import in place, print the ticket, then serve until one download.

use std::io::IsTerminal;
use std::{fs, path::PathBuf};

use clap::Args;
use sluice_core::{
    Error, Home,
    engine::{
        Event, Keep, N0_WARNING, Outgoing, Rate, RelayModeChoice, StopEnd, deadline, now_ms,
        parse_expiry, prepare_send_paths_with_rate, prepare_send_with_rate,
    },
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::{cli::CongestionArg, events, output::Output};

/// Sends files and folders to whoever has the ticket.
#[derive(Args)]
pub struct SendArgs {
    /// The files and folders to send, or `-` to send standard input as a raw blob (read to the
    /// end and copied into the store, because its root is known only then)
    #[arg(value_name = "PATH", required = true)]
    pub paths: Vec<PathBuf>,
    /// The relay that carries the transfer when a direct path fails
    #[arg(long, value_name = "URL")]
    pub relay: Option<String>,
    /// Use n0's public relays and DNS discovery (not run by this project)
    #[arg(long)]
    pub n0_relays: bool,
    /// How long the ticket works: 1h, 7d, or never
    #[arg(long, default_value = "24h", value_name = "WHEN")]
    pub expires: String,
    /// Keep serving until Ctrl+C instead of stopping after one download. Without this, a sender
    /// stops once every byte is delivered and the receiver has closed its connection, or 30
    /// seconds after the last byte if the receiver keeps the connection open, and in either case
    /// it first finishes a receipt it is writing, for up to 10 seconds. With a number, the send
    /// offers that many places: a receiver takes one with its first request, keeps it if it
    /// reconnects, and any endpoint without one is refused, so `--keep 2` serves two receivers
    #[arg(long, value_name = "N", num_args = 0..=1)]
    pub keep: Option<Option<u32>>,
    /// The UDP port to listen on, so a firewall rule can name it. Without it the port this home
    /// used last is tried first
    #[arg(long, value_name = "PORT")]
    pub port: Option<u16>,
    /// The congestion controller: cubic (default) or bbr3 (experimental)
    #[arg(long, value_enum, default_value_t = CongestionArg::Cubic, value_name = "NAME")]
    pub congestion: CongestionArg,
    /// Follow one file that is still being written, sending each segment as it is sealed, instead
    /// of sending what is there now
    #[arg(long)]
    pub live: bool,
    /// For --live, close the stream after the file has not grown for this many seconds
    #[arg(long, default_value_t = 2, value_name = "SECONDS")]
    pub close_after: u64,
    /// Cap the bytes this send offers per second, shared by its transfers, such as `50M` or
    /// `50MB`: `KB` is 1000 bytes and `KiB` 1024, and `K`, `M`, `G`, `T`, `P` alone are powers of 1024
    #[arg(long, value_name = "RATE")]
    pub limit_rate: Option<String>,
    /// Also print the ticket as a QR code on standard error, for a phone or a second screen. The
    /// code is the ticket, so a camera that can see this screen can take the file. `--qr=inverted`
    /// draws it for a dark terminal, which is what the line under the code suggests when the
    /// terminal does not say which background it has. The value needs `--qr=VALUE`: a space after
    /// `--qr` would make the path to send the flag's value
    #[arg(
        long,
        value_name = "HOW",
        num_args = 0..=1,
        default_missing_value = "auto",
        require_equals = true,
        value_enum
    )]
    pub qr: Option<crate::qr::Ask>,
    /// Do not offer the receiver a signed receipt for this send
    #[arg(long)]
    pub no_receipt: bool,
    /// Also meet a receiver at the relay's `/meet` on a short code. It needs `--relay`, and the code
    /// is printed beside the ticket
    #[arg(long)]
    pub code: bool,
}

pub fn run(args: &SendArgs, output: &Output) -> Result<u8, Error> {
    if args.qr.is_some() {
        crate::qr::check_terminal(std::io::stderr().is_terminal())?;
    }
    if args.code && args.relay.is_none() {
        return Err(Error::Policy(crate::short_code::NO_RELAY.to_string()));
    }
    let relay = RelayModeChoice::from_flags(args.relay.as_deref(), args.n0_relays)?;
    if args.n0_relays {
        output.write_stderr(&format!("{N0_WARNING}\n"));
    }
    let keep = match args.keep {
        None => Keep::One,
        Some(None) => Keep::UntilStopped,
        Some(Some(0)) => {
            return Err(Error::Policy(
                "--keep N counts receivers, so N has to be at least 1".to_string(),
            ));
        }
        Some(Some(count)) => Keep::Receivers(count),
    };
    if args.live && matches!(keep, Keep::Receivers(_)) {
        return Err(Error::Policy(
            "--keep N counts receivers of a fixed transfer, and a live send reads one stream"
                .to_string(),
        ));
    }
    let rate = args.limit_rate.as_deref().map(Rate::parse).transpose()?;
    let seconds = parse_expiry(&args.expires)?;
    let expiry = deadline(now_ms(), seconds);
    let stdin = args.paths.len() == 1 && args.paths[0] == std::path::Path::new("-");
    if !stdin
        && args
            .paths
            .iter()
            .any(|path| path == std::path::Path::new("-"))
    {
        return Err(Error::Policy(
            "standard input is one source, so send it on its own".to_string(),
        ));
    }
    if args.live && (stdin || args.paths.len() != 1) {
        return Err(Error::Policy(
            "a live send follows one regular file, so name exactly one path and no -".to_string(),
        ));
    }
    let paths = if stdin {
        Vec::new()
    } else {
        absolute_paths(&args.paths)?
    };
    serve(args, output, relay, expiry, stdin, &paths, rate, keep)
}

/// Opens the home, prepares the transfer and serves it, printing the ticket first.
#[allow(clippy::too_many_arguments)]
fn serve(
    args: &SendArgs,
    output: &Output,
    relay: RelayModeChoice,
    expiry: Option<u64>,
    stdin: bool,
    paths: &[PathBuf],
    rate: Option<std::sync::Arc<Rate>>,
    keep: Keep,
) -> Result<u8, Error> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Storage(format!("cannot start the transfer runtime: {e}")))?;
    runtime.block_on(async {
        let home = Home::open(&Home::locate()?)?;
        let mut outgoing = if args.live {
            sluice_core::engine::prepare_live_with_rate(
                &home,
                &paths[0],
                relay,
                args.congestion.into(),
                expiry,
                args.port,
                std::time::Duration::from_secs(args.close_after),
                rate,
            )
            .await?
        } else if stdin {
            sluice_core::engine::prepare_send_stdin_with_rate(
                &home,
                relay,
                args.congestion.into(),
                expiry,
                args.port,
                rate,
            )
            .await?
        } else {
            outgoing(&home, paths, args, relay, expiry, rate).await?
        };
        outgoing.reserve(keep);
        if args.no_receipt {
            outgoing.no_receipt();
        }
        let ticket = outgoing.ticket.encode();
        // A code is claimed before anything is printed: a refusal here must not leave a ticket or a
        // QR code on the screen, because neither is a code.
        let claim = if args.code {
            let Some(relay) = args.relay.as_deref() else {
                return Err(Error::Policy(crate::short_code::NO_RELAY.to_string()));
            };
            Some(crate::short_code::claim(relay, &ticket).await?)
        } else {
            None
        };
        if let Some(asked) = args.qr {
            crate::qr::write(output, &ticket, asked)?;
        }
        match &claim {
            Some((_, _, code)) => events::ticket_with_code(*output, &ticket, code)?,
            None => events::ticket(*output, &ticket)?,
        }
        let (tx, rx) = unbounded_channel();
        let printer = events::printer(*output, rx, "sending");
        let meeting_task =
            claim.map(|(ws, sender, _)| tokio::spawn(crate::short_code::drive_sender(ws, sender)));
        let end = serve_until_interrupted(outgoing, keep, &tx).await;
        if let Some(task) = meeting_task {
            task.abort();
        }
        drop(tx);
        let printed = printer
            .await
            .map_err(|e| Error::Bug(format!("the event printer stopped: {e}")))?;
        printed?;
        match end? {
            StopEnd::Downloaded | StopEnd::Interrupted => Ok(0),
            StopEnd::Expired => {
                output.write_stderr("the ticket expired, so this send stopped serving it\n");
                Ok(0)
            }
        }
    })
}

/// Serves until the send's own stop. With `--keep`, Ctrl+C is how a send ends, and the engine takes
/// it as the end of serving. Without it, the send waits for one download, and Ctrl+C before that
/// download means the send did not finish: the serving is dropped, which closes the send's store and
/// removes its folder, and the command ends as cancelled.
pub(crate) async fn serve_until_interrupted(
    outgoing: Outgoing,
    keep: Keep,
    events: &UnboundedSender<Event>,
) -> Result<StopEnd, Error> {
    if !matches!(keep, Keep::One) {
        return outgoing.serve(keep, events).await;
    }
    tokio::select! {
        end = outgoing.serve(keep, events) => end,
        _ = tokio::signal::ctrl_c() => Err(Error::Cancelled),
    }
}

/// Every path as an absolute one, made once: the store's import and export refuse a relative path,
/// and a path that is resolved here means the same file whatever the current folder does later.
fn absolute_paths(paths: &[PathBuf]) -> Result<Vec<PathBuf>, Error> {
    paths
        .iter()
        .map(|path| {
            std::path::absolute(path)
                .map_err(|e| Error::Policy(format!("cannot resolve {}: {e}", path.display())))
        })
        .collect()
}

/// One regular file keeps the single-file shape; anything else is a tree of several arguments.
async fn outgoing(
    home: &Home,
    paths: &[PathBuf],
    args: &SendArgs,
    relay: RelayModeChoice,
    expiry: Option<u64>,
    rate: Option<std::sync::Arc<Rate>>,
) -> Result<Outgoing, Error> {
    let one_file = paths.len() == 1 && fs::metadata(&paths[0]).is_ok_and(|meta| meta.is_file());
    if one_file {
        prepare_send_with_rate(
            home,
            &paths[0],
            relay,
            args.congestion.into(),
            expiry,
            args.port,
            rate,
        )
        .await
    } else {
        prepare_send_paths_with_rate(
            home,
            paths,
            relay,
            args.congestion.into(),
            expiry,
            args.port,
            rate,
        )
        .await
    }
}
