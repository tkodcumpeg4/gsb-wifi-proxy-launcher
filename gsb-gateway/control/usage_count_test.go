package main

import (
	"crypto/tls"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

func TestDuePing(t *testing.T) {
	// 22:30 UTC is already the next day in Turkey.
	now := time.Date(2026, 12, 31, 22, 30, 0, 0, time.UTC)
	for _, tc := range []struct {
		name            string
		on              bool
		last            string
		due, month, new bool
	}{
		{"notice not accepted", false, "", false, false, false},
		{"first ever", true, "", true, true, true},
		{"yesterday, last month", true, "2026-12-31", true, true, false},
		{"already today", true, "2027-01-01", false, false, false},
		{"same month", true, "2027-01-20", true, false, false}, // clock was wrong
		{"damaged", true, "x", true, true, false},
	} {
		p, day, due := duePing(Config{UsageCount: tc.on, UsageCountDay: tc.last}, now)
		if day != "2027-01-01" || due != tc.due || p.Month != tc.month || p.New != tc.new {
			t.Errorf("%s: %+v %s %v", tc.name, p, day, due)
		}
	}
	if defaultConfig().UsageCount {
		t.Error("nothing may be sent before the notice was accepted")
	}
}

// What leaves the machine is exactly the four fields the user was told about.
func TestUsagePingCarriesNothingElse(t *testing.T) {
	var body map[string]any
	var head http.Header
	status := 204
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		raw, _ := io.ReadAll(r.Body)
		json.Unmarshal(raw, &body)
		head = r.Header
		w.WriteHeader(status)
	}))
	defer srv.Close()
	if err := sendUsagePing(srv.Client(), srv.URL, usagePing{Version: "1", OS: "linux", Month: true}); err != nil {
		t.Fatal(err)
	}
	if len(body) != 4 || body["v"] != "1" || body["os"] != "linux" || body["month"] != true || body["new"] != false {
		t.Errorf("body %v", body)
	}
	for h := range head {
		if h != "Content-Type" && h != "Content-Length" && h != "Accept-Encoding" {
			t.Errorf("unexpected header %s: %v", h, head[h])
		}
	}
	status = 503
	if sendUsagePing(srv.Client(), srv.URL, usagePing{}) == nil {
		t.Error("a refused report must be retried")
	}
}

// The report goes through the active proxy, which is told an IP and not the
// counter's name, and a server that cannot prove who it is gets nothing.
func TestUsagePingRoute(t *testing.T) {
	reached := false
	srv := httptest.NewTLSServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { reached = true }))
	defer srv.Close()
	ln, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	asked := make(chan string, 1)
	go func() { // the smallest CONNECT proxy
		c, err := ln.Accept()
		if err != nil {
			return
		}
		defer c.Close()
		head, _ := readHeaderBlock(c)
		asked <- string(head)
		up, err := net.Dial("tcp4", srv.Listener.Addr().String())
		if err != nil {
			return
		}
		defer up.Close()
		io.WriteString(c, "HTTP/1.1 200 OK\r\n\r\n")
		go io.Copy(up, c)
		io.Copy(c, up)
	}()

	cfgMu.Lock()
	old := cfg
	cfg = &Config{ActiveProxyHost: "127.0.0.1", ActiveProxyPort: ln.Addr().(*net.TCPAddr).Port}
	cfgMu.Unlock()
	dohCache.Lock()
	dohCache.m["counter.test"] = dohEntry{ip: "192.0.2.7", exp: time.Now().Add(time.Minute)}
	dohCache.Unlock()
	defer func() {
		cfgMu.Lock()
		cfg = old
		cfgMu.Unlock()
		dohCache.Lock()
		delete(dohCache.m, "counter.test")
		dohCache.Unlock()
	}()

	err = sendUsagePing(usageCountClient, "https://counter.test/ping", usagePing{})
	var cert *tls.CertificateVerificationError
	if !errors.As(err, &cert) || reached {
		t.Errorf("a self-signed server must be refused: %v, reached %v", err, reached)
	}
	if head := <-asked; !strings.HasPrefix(head, "CONNECT 192.0.2.7:443 ") || strings.Contains(head, "counter.test") {
		t.Errorf("proxy was asked %q", head)
	}
}
