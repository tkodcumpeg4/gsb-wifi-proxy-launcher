package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"math/rand/v2"
	"net"
	"net/http"
	"net/url"
	"runtime"
	"time"
)

// Anonymous usage count: once the user has gone past the start-up notice that
// describes it (config usage_count), the gateway says "active today" once a
// day, so the number of messages is the number of active installations. There
// is no user or device ID: this side remembers when it last reported and only
// says whether that was in this month. The server is counter/worker.js.

// usageCountURL is the counter's https address. Empty: the build has no
// counter, the notice leaves it out and nothing is ever sent.
var usageCountURL = "https://olcum--default.zorven.dev/ping"

// appVersion is the release this source is for; raise it with each tag.
const appVersion = "1.4.0"

// usagePing is all that leaves the machine.
type usagePing struct {
	Version string `json:"v"`
	OS      string `json:"os"`
	Month   bool   `json:"month"` // first report this month
	New     bool   `json:"new"`   // first report ever
}

// The server counts days in Turkish time; so do we.
var usageZone = time.FixedZone("TRT", 3*3600)

// duePing returns the message to send now, or false when the user has not
// accepted the notice or today is already reported.
func duePing(c Config, now time.Time) (p usagePing, day string, due bool) {
	day = now.In(usageZone).Format(time.DateOnly)
	last := c.UsageCountDay
	if !c.UsageCount || last == day {
		return p, day, false
	}
	return usagePing{
		Version: appVersion,
		OS:      runtime.GOOS,
		Month:   len(last) < 7 || last[:7] != day[:7],
		New:     last == "",
	}, day, true
}

// usageCountLoop reports once a day. The random wait keeps installations that
// start together, as after a power cut, from reporting at the same moment.
func usageCountLoop() {
	if usageCountURL == "" {
		return
	}
	for {
		time.Sleep(time.Minute + rand.N(9*time.Minute))
		p, day, due := duePing(getConfig(), time.Now())
		if due && sendUsagePing(usageCountClient, usageCountURL, p) == nil {
			updateConfig(func(c *Config) { c.UsageCountDay = day })
		}
	}
}

func sendUsagePing(client *http.Client, to string, p usagePing) error {
	body, err := json.Marshal(p)
	if err != nil {
		return err
	}
	req, err := http.NewRequest(http.MethodPost, to, bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("User-Agent", "") // sends none
	res, err := client.Do(req)
	if err != nil {
		return err
	}
	res.Body.Close()
	if res.StatusCode/100 != 2 {
		return fmt.Errorf("sayaç yanıtı: %s", res.Status)
	}
	return nil
}

// usageCountClient reaches the counter only through the active proxy: the
// server sees the proxy's address instead of the user's, and an installation
// that cannot get out is not in use. The proxy is given an IP, not the name.
var usageCountClient = &http.Client{
	Timeout: 20 * time.Second,
	Transport: &http.Transport{
		DisableKeepAlives: true,
		DialTLSContext: func(ctx context.Context, _, addr string) (net.Conn, error) {
			host, port, err := net.SplitHostPort(addr)
			if err != nil {
				return nil, err
			}
			ip := dohResolve(host, 4*time.Second)
			if ip == "" {
				return nil, fmt.Errorf("%s çözümlenemedi", host)
			}
			conn, code, line, err := connectTunnel(net.JoinHostPort(ip, port), 8*time.Second)
			if err != nil {
				return nil, err
			}
			if code != 200 {
				conn.Close()
				return nil, fmt.Errorf("CONNECT reddedildi: %s", line)
			}
			tc := tls.Client(conn, &tls.Config{ServerName: host})
			if err := tc.HandshakeContext(ctx); err != nil {
				conn.Close()
				return nil, err
			}
			return tc, nil
		},
	},
	// A redirect could lead anywhere, plain HTTP included.
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
}

func usageCountStatus(c Config) map[string]any {
	u, err := url.Parse(usageCountURL)
	return map[string]any{"available": err == nil && u.Scheme == "https", "accepted": c.UsageCount}
}

// apiUsageAccept: the user read the start-up notice and went on.
func apiUsageAccept(w http.ResponseWriter, r *http.Request) {
	updateConfig(func(c *Config) { c.UsageCount = true })
	writeJSON(w, 200, map[string]any{"ok": true})
}
