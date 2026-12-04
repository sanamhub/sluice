package sluice

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"regexp"
	"testing"
)

func TestAFileSentThroughGoArrivesWhole(t *testing.T) {
	dir := t.TempDir()
	source := filepath.Join(dir, "hello.txt")
	if err := os.WriteFile(source, []byte("hello from Go"), 0o644); err != nil {
		t.Fatal(err)
	}
	client, err := NewClient(&ClientOptions{Home: filepath.Join(dir, "home")})
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()

	send, err := client.Send([]string{source}, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer send.Close()
	ticket := send.Ticket()
	if !regexp.MustCompile(`^sluice1`).MatchString(ticket) {
		t.Fatalf("ticket %q", ticket)
	}

	entries, err := client.Inspect(ticket)
	if err != nil {
		t.Fatal(err)
	}
	if len(entries) != 1 || entries[0].Path != "hello.txt" || entries[0].Size != 13 {
		t.Fatalf("entries %+v", entries)
	}

	out := filepath.Join(dir, "out")
	receive, err := client.Receive(ticket, out, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer receive.Close()
	raw, err := receive.Wait()
	if err != nil {
		t.Fatal(err)
	}
	var outcome struct {
		Outcome string `json:"outcome"`
	}
	if err := json.Unmarshal(raw, &outcome); err != nil || outcome.Outcome != "received" {
		t.Fatalf("outcome %s", raw)
	}
	got, err := os.ReadFile(filepath.Join(out, "hello.txt"))
	if err != nil || string(got) != "hello from Go" {
		t.Fatalf("got %q, %v", got, err)
	}
}

func TestABadTicketIsAnError(t *testing.T) {
	client, err := NewClient(&ClientOptions{Home: filepath.Join(t.TempDir(), "home")})
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	_, err = client.Receive("not-a-ticket", t.TempDir(), nil)
	var e *Error
	if !errors.As(err, &e) || e.Message == "" {
		t.Fatalf("err %v", err)
	}
}

func TestTheVersionIsTheNativeLibrarys(t *testing.T) {
	if !regexp.MustCompile(`^\d+\.\d+\.\d+`).MatchString(Version()) {
		t.Fatalf("version %q", Version())
	}
}
