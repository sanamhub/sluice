"""Drive a running Sluice daemon from Python, through stubs generated from proto/sluice/v1.

Generate the stubs once, from the repository root:

    python -m grpc_tools.protoc -I proto --python_out=sdk/clients/python \
        --grpc_python_out=sdk/clients/python proto/sluice/v1/control.proto

Then, with `sluice daemon --root <folder>` running:

    python sdk/clients/python/sluice_client.py

The daemon listens on a Unix socket in its home, `$SLUICE_HOME/run/control.sock`, in a folder only
this user can open (ADR 0037). gRPC's `unix:` target dials it; nothing listens on a TCP port.

gRPC's C core names a `unix:` target's authority after the socket path, percent-encoded, and the
daemon's HTTP/2 server refuses a `%` in `:authority` with PROTOCOL_ERROR. The channel sends
`localhost` instead, which is what gRPC's Go and JavaScript clients send for a socket.
"""

import json
import os
import sys
from pathlib import Path

import grpc

sys.path.insert(0, str(Path(__file__).parent))
from sluice.v1 import control_pb2, control_pb2_grpc  # noqa: E402  (generated)


def socket_path() -> str:
    """The daemon's socket for the home `sluice` would use."""
    home = os.environ.get("SLUICE_HOME")
    if not home:
        data = os.environ.get("XDG_DATA_HOME") or str(Path.home() / ".local" / "share")
        if sys.platform == "darwin":
            data = str(Path.home() / "Library" / "Application Support")
        home = str(Path(data) / "sluice")
    return str(Path(home).resolve() / "run" / "control.sock")


def main() -> int:
    options = [("grpc.default_authority", "localhost")]
    with grpc.insecure_channel(f"unix:{socket_path()}", options=options) as channel:
        control = control_pb2_grpc.ControlServiceStub(channel)
        version = control.Version(control_pb2.VersionRequest(), timeout=10)
        roots = control.ListRoots(control_pb2.ListRootsRequest(), timeout=10)
        jobs = control.ListJobs(control_pb2.ListJobsRequest(), timeout=10)
    print(
        json.dumps(
            {
                "version": version.version,
                "protocol": version.protocol,
                "roots": [root.name for root in roots.roots],
                "jobs": len(jobs.jobs),
            }
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
