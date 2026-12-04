# Clients for a running daemon

`proto/sluice/v1/control.proto` is the daemon's control interface (ADR 0037, `SPEC.md` section 11),
and a client in any language gRPC supports is generated from it (ADR 0017, out of process). The
in-process bindings in `sdk/` run the engine inside a program; these drive a `sluice daemon` that is
already running, over a socket or pipe only its user can open. Nothing listens on a TCP port.

| Language | How the client is made | Example |
|---|---|---|
| Python | `grpcio-tools` generates stubs from the schema | `python/sluice_client.py` |
| JavaScript (Bun) | `@grpc/proto-loader` reads the schema at load time | `js/sluice-client.mjs` |
| Any other | `buf generate` or `protoc` with the language's gRPC plugin | Dial `unix:$SLUICE_HOME/run/control.sock` |

Both examples call `Version`, `ListRoots` and `ListJobs` and print one JSON line. The `clients`
workflow starts a daemon on Linux and runs both against it, so a change to the schema or the daemon
that breaks a generated client fails CI.

```sh
sluice daemon --root ~/Shared &

python -m pip install -r sdk/clients/python/requirements.txt
python -m grpc_tools.protoc -I proto --python_out=sdk/clients/python \
    --grpc_python_out=sdk/clients/python proto/sluice/v1/control.proto
python sdk/clients/python/sluice_client.py

bun install --cwd sdk/clients/js
bun sdk/clients/js/sluice-client.mjs
```

The socket is `$SLUICE_HOME/run/control.sock`, or under `sluice`'s data folder when `SLUICE_HOME` is
unset. On Windows the daemon listens on a named pipe instead, which gRPC's Python and JavaScript clients
cannot dial; use the in-process bindings there, or the CLI's `--json` output.

The generated Python files (`sdk/clients/python/sluice/`) are not committed: the schema is the source.
