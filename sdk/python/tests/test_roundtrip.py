"""A file goes out and comes back through the Python module."""

import json
import pathlib
import tempfile

import sluice


def test_a_file_goes_out_and_comes_back():
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        source = root / "hello.txt"
        source.write_bytes(b"hello from python")
        client = sluice.Sluice(sluice.Config(home=str(root / "home")))
        send = client.send([str(source)])
        ticket = send.ticket()
        assert ticket.startswith("sluice1")
        assert [e.path for e in client.inspect(ticket)] == ["hello.txt"]

        recv = client.receive(ticket, str(root / "out"))
        outcome = json.loads(recv.wait())
        assert outcome["outcome"] == "received"
        assert (root / "out" / "hello.txt").read_bytes() == b"hello from python"
        assert json.loads(send.wait())["outcome"] == "sent"


def test_a_bad_ticket_raises_a_policy_error():
    client = sluice.Sluice(sluice.Config())
    try:
        client.receive("not a ticket", ".")
    except sluice.SluiceError.Policy:
        return
    raise AssertionError("no error")


if __name__ == "__main__":
    test_a_file_goes_out_and_comes_back()
    test_a_bad_ticket_raises_a_policy_error()
    print("ok")
