// Package sluice sends and receives files with Sluice: verified, resumable and peer to peer.
//
// It binds the C ABI of sdk/sluice-ffi (ADR 0017, ADR 0042), with JSON across the boundary. Build
// the native library with `cargo build -p sluice-ffi --release` and point cgo at it:
//
//	CGO_LDFLAGS="-L/path/to/target/release" go build
//
// At run time the library must be on the loader's path (LD_LIBRARY_PATH, DYLD_LIBRARY_PATH, or
// beside the program on Windows).
package sluice

/*
#cgo CFLAGS: -I${SRCDIR}/../sluice-ffi/include
#cgo LDFLAGS: -lsluice_ffi
#include <stdlib.h>
#include "sluice.h"
*/
import "C"

import (
	"encoding/json"
	"errors"
	"path/filepath"
	"strings"
	"sync"
	"time"
	"unsafe"
)

// Error is a failed call, with the engine's kind: network, verify, storage, policy, cancelled or bug.
type Error struct {
	Kind    string `json:"kind"`
	Message string `json:"message"`
}

func (e *Error) Error() string { return e.Kind + ": " + e.Message }

// ClientOptions says how a client reaches peers and where it keeps its stores.
type ClientOptions struct {
	// Home is the Sluice home; empty is the one the CLI uses.
	Home string `json:"home,omitempty"`
	// Relay is a relay URL, such as a self-hosted sluice-relay.
	Relay string `json:"relay,omitempty"`
	// N0Relays uses the public relays run by n0, the makers of iroh.
	N0Relays bool `json:"n0_relays,omitempty"`
}

// SendOptions says how a send serves its ticket.
type SendOptions struct {
	// Keep is nil to stop after one download, 0 to serve until cancelled, n to serve n receivers.
	Keep *uint32 `json:"keep,omitempty"`
	// ExpiresIn is seconds until the ticket expires; nil is the CLI's default.
	ExpiresIn *uint64 `json:"expires_in,omitempty"`
}

// ReceiveOptions says how a receive saves what it fetches.
type ReceiveOptions struct {
	// Force replaces files that already exist.
	Force bool `json:"force,omitempty"`
	// Include holds globs of the paths to fetch; empty fetches everything.
	Include []string `json:"include,omitempty"`
	// Mirrors holds tickets of other senders of the same content, fetched from at once.
	Mirrors []string `json:"mirrors,omitempty"`
}

// Entry is one entry of a ticket's manifest.
type Entry struct {
	Path    string `json:"path"`
	Kind    string `json:"kind"`
	Size    uint64 `json:"size"`
	MtimeMs uint64 `json:"mtime_ms"`
}

// Version is the native library's version, such as "0.2.0".
func Version() string { return C.GoString(C.sluice_version()) }

// take copies a string the library returned and frees it.
func take(text *C.char) (string, bool) {
	if text == nil {
		return "", false
	}
	defer C.sluice_string_free(text)
	return C.GoString(text), true
}

func failure(text *C.char) error {
	body, ok := take(text)
	if !ok {
		return &Error{Kind: "bug", Message: "the call failed and gave no reason"}
	}
	var e Error
	if json.Unmarshal([]byte(body), &e) != nil || e.Kind == "" {
		return &Error{Kind: "bug", Message: body}
	}
	return &e
}

// cstring is a C copy of s, or nil for an empty s; free it with free.
func cstring(s string) *C.char {
	if s == "" {
		return nil
	}
	return C.CString(s)
}

func free(s *C.char) {
	if s != nil {
		C.free(unsafe.Pointer(s))
	}
}

func config(v any) (*C.char, error) {
	if v == nil {
		return nil, nil
	}
	body, err := json.Marshal(v)
	if err != nil {
		return nil, err
	}
	return C.CString(string(body)), nil
}

// Client is one engine runtime, shared by every transfer it starts. Close transfers before it.
type Client struct {
	mu     sync.Mutex
	handle *C.SluiceClient
}

// ErrClosed is returned by a call on a closed client or transfer.
var ErrClosed = errors.New("sluice: closed")

// NewClient starts a client; nil options are the defaults.
func NewClient(options *ClientOptions) (*Client, error) {
	if options == nil {
		options = &ClientOptions{}
	}
	cfg, err := config(options)
	if err != nil {
		return nil, err
	}
	defer free(cfg)
	var cerr *C.char
	handle := C.sluice_client_new(cfg, &cerr)
	if handle == nil {
		return nil, failure(cerr)
	}
	return &Client{handle: handle}, nil
}

func (c *Client) live() (*C.SluiceClient, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.handle == nil {
		return nil, ErrClosed
	}
	return c.handle, nil
}

// Close frees the client.
func (c *Client) Close() {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.handle != nil {
		C.sluice_client_free(c.handle)
		c.handle = nil
	}
}

// Send starts sending paths. The ticket is ready on return; nil options are the defaults.
func (c *Client) Send(paths []string, options *SendOptions) (*Transfer, error) {
	handle, err := c.live()
	if err != nil {
		return nil, err
	}
	absolute := make([]string, len(paths))
	for i, p := range paths {
		if absolute[i], err = filepath.Abs(p); err != nil {
			return nil, err
		}
	}
	list, err := config(absolute)
	if err != nil {
		return nil, err
	}
	defer free(list)
	var cfg *C.char
	if options != nil {
		if cfg, err = config(options); err != nil {
			return nil, err
		}
		defer free(cfg)
	}
	var cerr *C.char
	transfer := C.sluice_send(handle, list, cfg, &cerr)
	if transfer == nil {
		return nil, failure(cerr)
	}
	return &Transfer{handle: transfer}, nil
}

// Receive starts receiving ticket into the folder out; nil options are the defaults.
func (c *Client) Receive(ticket, out string, options *ReceiveOptions) (*Transfer, error) {
	handle, err := c.live()
	if err != nil {
		return nil, err
	}
	if out, err = filepath.Abs(out); err != nil {
		return nil, err
	}
	cticket, cout := C.CString(strings.TrimSpace(ticket)), C.CString(out)
	defer free(cticket)
	defer free(cout)
	var cfg *C.char
	if options != nil {
		if cfg, err = config(options); err != nil {
			return nil, err
		}
		defer free(cfg)
	}
	var cerr *C.char
	transfer := C.sluice_receive(handle, cticket, cout, cfg, &cerr)
	if transfer == nil {
		return nil, failure(cerr)
	}
	return &Transfer{handle: transfer}, nil
}

// Inspect lists what ticket offers, read from its manifest without fetching content.
func (c *Client) Inspect(ticket string) ([]Entry, error) {
	handle, err := c.live()
	if err != nil {
		return nil, err
	}
	cticket := C.CString(strings.TrimSpace(ticket))
	defer free(cticket)
	var cerr *C.char
	listed, ok := take(C.sluice_inspect(handle, cticket, &cerr))
	if !ok {
		return nil, failure(cerr)
	}
	var entries []Entry
	if err := json.Unmarshal([]byte(listed), &entries); err != nil {
		return nil, err
	}
	return entries, nil
}

// Transfer is a send or a receive running in the background. Events and the outcome are the JSON
// objects `sluice --json` prints. Closing a running transfer cancels it.
type Transfer struct {
	mu     sync.Mutex
	handle *C.SluiceTransfer
}

func (t *Transfer) live() (*C.SluiceTransfer, error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.handle == nil {
		return nil, ErrClosed
	}
	return t.handle, nil
}

// Ticket is the ticket of a send, and empty for a receive.
func (t *Transfer) Ticket() string {
	handle, err := t.live()
	if err != nil {
		return ""
	}
	ticket, _ := take(C.sluice_transfer_ticket(handle))
	return ticket
}

// NextEvent waits up to timeout for the next event; false when none came or the transfer ended.
func (t *Transfer) NextEvent(timeout time.Duration) (json.RawMessage, bool) {
	handle, err := t.live()
	if err != nil {
		return nil, false
	}
	ms := timeout.Milliseconds()
	if ms < 0 {
		ms = 0
	}
	event, ok := take(C.sluice_transfer_next_event(handle, C.uint32_t(min(ms, int64(^uint32(0))))))
	return json.RawMessage(event), ok
}

// Wait blocks until the transfer ends and returns its outcome.
func (t *Transfer) Wait() (json.RawMessage, error) {
	handle, err := t.live()
	if err != nil {
		return nil, err
	}
	var cerr *C.char
	outcome, ok := take(C.sluice_transfer_wait(handle, &cerr))
	if !ok {
		return nil, failure(cerr)
	}
	return json.RawMessage(outcome), nil
}

// Cancel stops the transfer. A receive keeps its partial store, so receiving again resumes.
func (t *Transfer) Cancel() {
	if handle, err := t.live(); err == nil {
		C.sluice_transfer_cancel(handle)
	}
}

// Close frees the transfer, cancelling it if it still runs.
func (t *Transfer) Close() {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.handle != nil {
		C.sluice_transfer_free(t.handle)
		t.handle = nil
	}
}
