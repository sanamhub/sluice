# sluice-transfer

Sluice for Python: send a file or a folder to anyone with a ticket, verified block by block and
resumable after any interruption. The engine runs in process; there is no daemon to start.

```python
import json
import sluice

client = sluice.Sluice(sluice.Config())
send = client.send(["holiday.mov"])
print(send.ticket())          # give this to the receiver

recv = client.receive(ticket, "inbox")
while (event := recv.next_event(1000)) is not None:
    print(json.loads(event))  # the events of `sluice --json`
print(json.loads(recv.wait()))
```

`inspect(ticket)` lists what a ticket offers without fetching it. Errors are raised as
`sluice.SluiceError` subclasses: `Network`, `Verify`, `Storage`, `Policy`, `Cancelled` and `Bug`.

Build from a checkout with `maturin develop` in `sdk/python`.
