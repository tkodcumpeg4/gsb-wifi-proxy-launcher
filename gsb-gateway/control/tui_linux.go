//go:build linux && !android

package main

import (
	"fmt"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gdamore/tcell/v2"
	"github.com/rivo/tview"
	"golang.org/x/term"
)

// The interactive settings screen: the web panel's sections as tabs in the
// terminal, driven through the gateway's HTTP API (cli_linux.go).

type tui struct {
	c        *cliClient
	app      *tview.Application
	pages    *tview.Pages
	tabs     *tview.TextView
	header   *tview.TextView
	dash     *tview.TextView
	footer   *tview.TextView
	login    *tview.Form
	table    *tview.Table
	filter   *tview.InputField
	network  *tview.Form
	relay    *tview.Form
	xferForm *tview.Form

	embedded bool     // the gateway runs inside this process
	tty      *os.File // the terminal, while stdout goes to the log

	mu       sync.Mutex
	st       *cliStatus
	rates    []float64
	lastB    int64
	lastT    time.Time
	rendered bool // forms filled from the first status
	busy     bool // a programmatic update is changing form widgets
	msg      string
	current  int
}

var tuiPages = []struct{ id, title, keys string }{
	{"durum", "Durum", "[t] sanal adaptör  [s] sistem proxy  [h] hız testi  [8] 8.8.8.8 testi"},
	{"giris", "Proxy Girişi", "Tab: alanlar arası  Enter: düğme"},
	{"liste", "Proxy Listesi", "Enter: seç  [a] ekle  [r] listeyi tara  [/] ara"},
	{"ag", "Ağ Ayarları", "Boşluk: aç/kapat  (değişiklik hemen uygulanır)"},
	{"role", "UDP Rölesi", "Tab: alanlar arası  Enter: düğme"},
	{"aktar", "Aktar", "Tab: kod → PIN → İçe aktar → Telefona aktar (QR)"},
}

func runTUI(c *cliClient, api, dir string) int {
	u := &tui{c: c, tty: os.Stdout}
	if !c.reachable() {
		if api != webUIAddr {
			fmt.Fprintf(os.Stderr, "hata: %s üzerinde gsb-gateway yok\n", api)
			return 1
		}
		fmt.Println("gsb-gateway çalışmıyor; bu terminalde başlatılıyor…")
		tty, err := embedGateway(c, dir)
		u.tty = tty
		if err != nil {
			fmt.Fprintln(tty, "hata:", err)
			return 1
		}
		u.embedded = true
	}
	u.build()
	go u.refreshLoop()
	if err := u.app.Run(); err != nil {
		fmt.Fprintln(u.tty, "hata:", err)
		return 1
	}
	if u.embedded {
		fmt.Fprintln(u.tty, "gsb-gateway durduruluyor…")
		saveUsage()
		stopTUN()
	}
	return 0
}

func (u *tui) build() {
	tview.Styles.PrimitiveBackgroundColor = tcell.ColorDefault
	tview.Styles.ContrastBackgroundColor = tcell.NewRGBColor(0x2a, 0x2f, 0x45)
	tview.Styles.MoreContrastBackgroundColor = tcell.NewRGBColor(0x3b, 0x2f, 0x6b)
	tview.Styles.BorderColor = tcell.NewRGBColor(0x45, 0x4d, 0x6b)
	tview.Styles.TitleColor = tcell.NewRGBColor(0xa7, 0x8b, 0xfa)

	u.app = tview.NewApplication().EnableMouse(true)
	u.header = tview.NewTextView().SetDynamicColors(true)
	u.tabs = tview.NewTextView().SetDynamicColors(true).SetRegions(true).SetWrap(false)
	u.tabs.SetHighlightedFunc(func(added, _, _ []string) {
		if len(added) > 0 {
			if i, err := strconv.Atoi(added[0]); err == nil {
				u.show(i)
			}
		}
	})
	u.footer = tview.NewTextView().SetDynamicColors(true)
	u.pages = tview.NewPages()

	u.dash = tview.NewTextView().SetDynamicColors(true).SetScrollable(true)
	u.dash.SetBorder(true).SetTitle(" Durum ")
	u.dash.SetInputCapture(func(ev *tcell.EventKey) *tcell.EventKey {
		switch ev.Rune() {
		case 'h':
			u.speedTest()
		case '8':
			u.test8888()
		default:
			return ev
		}
		return nil
	})
	u.pages.AddPage("durum", u.dash, true, true)

	u.login = tview.NewForm().
		AddInputField("Kullanıcı adı", "", 32, nil, nil).
		AddPasswordField("Parola", "", 32, '•', nil).
		AddButton("Kaydet ve Bağlan", u.saveLogin)
	u.login.SetBorder(true).SetTitle(" Proxy Girişi ")
	u.pages.AddPage("giris", u.login, true, false)

	u.filter = tview.NewInputField().SetLabel("Ara: ").SetFieldWidth(30).
		SetChangedFunc(func(string) { u.renderTable() })
	u.filter.SetDoneFunc(func(tcell.Key) { u.app.SetFocus(u.table) })
	u.table = tview.NewTable().SetSelectable(true, false).SetFixed(1, 0)
	u.table.SetSelectedFunc(func(row, _ int) { u.selectProxy(row) })
	u.table.SetInputCapture(func(ev *tcell.EventKey) *tcell.EventKey {
		switch ev.Rune() {
		case 'a':
			u.addProxyDialog()
		case 'r':
			u.scan()
		case '/':
			u.app.SetFocus(u.filter)
		default:
			return ev
		}
		return nil
	})
	list := tview.NewFlex().SetDirection(tview.FlexRow).
		AddItem(u.filter, 1, 0, false).
		AddItem(u.table, 0, 1, true)
	list.SetBorder(true).SetTitle(" Proxy Listesi ")
	u.pages.AddPage("liste", list, true, false)

	// AddDropDown fires its handler while the form is still being built.
	u.busy = true
	u.network = tview.NewForm().
		AddCheckbox("WARP-Shield (soket havuzu + DoH)", true, func(bool) { u.applyNetwork() }).
		AddCheckbox("TLS maskeleme (ClientHello)", true, func(bool) { u.applyNetwork() }).
		AddDropDown("Maskeleme yöntemi", []string{"version", "split"}, 0, func(string, int) { u.applyNetwork() }).
		AddCheckbox("IP bağlantı modu (adı gizle)", false, func(bool) { u.applyNetwork() }).
		AddCheckbox("Wi-Fi adaptör kilidi", true, func(on bool) { u.applyBindWifi(on) })
	u.busy = false
	u.network.SetBorder(true).SetTitle(" Ağ Ayarları ")
	u.pages.AddPage("ag", u.network, true, false)

	u.relay = tview.NewForm().
		AddInputField("Röle adresi (IP:443)", "", 30, nil, nil).
		AddPasswordField("Token", "", 40, '•', nil).
		AddInputField("Sertifika SHA-256", "", 70, nil, nil).
		AddButton("Kaydet", u.saveRelay).
		AddButton("Röleyi test et", u.testRelay)
	u.relay.SetBorder(true).SetTitle(" UDP Rölesi ")
	u.pages.AddPage("role", u.relay, true, false)

	// One form (tview cannot Tab between forms, and always puts the buttons
	// below the fields): code → PIN → İçe aktar → Telefona aktar. The QR for
	// the phone opens in its own window sized to the code.
	u.xferForm = tview.NewForm().
		AddInputField("Başka cihazın kodu", "", 0, nil, nil).
		AddInputField("PIN", "", 8, tview.InputFieldInteger, nil).
		AddButton("İçe aktar", u.importCode).
		AddButton("Telefona aktar (QR göster)", u.exportCode)
	help := tview.NewTextView().SetDynamicColors(true).SetText(
		"[#9aa6c4]Telefona aktar: QR kodu telefonda GSB Gateway → Bilgisayardan aktar ile okutun ve PIN'i girin.\n" +
			"İçe aktar: başka bir bilgisayarın \"Telefona Aktar\" kodunu (GSB1.…) ve PIN'ini yapıştırın.\n\n" +
			"Kod proxy'yi, kullanıcı adını, parolayı, eklenen proxy'leri ve UDP rölesini taşır; PIN olmadan açılamaz ve 10 dakika sonra geçersiz olur.[-]")
	xfer := tview.NewFlex().SetDirection(tview.FlexRow).
		AddItem(u.xferForm, 9, 0, true).
		AddItem(help, 0, 1, false)
	xfer.SetBorder(true).SetTitle(" Aktar ")
	u.pages.AddPage("aktar", xfer, true, false)

	root := tview.NewFlex().SetDirection(tview.FlexRow).
		AddItem(u.header, 3, 0, false).
		AddItem(u.tabs, 1, 0, false).
		AddItem(u.pages, 0, 1, true).
		AddItem(u.footer, 2, 0, false)
	u.app.SetRoot(root, true)
	u.app.SetInputCapture(u.keys)
	u.show(0)
	u.renderHeader()
}

// keys handles the global shortcuts; letters only when no text field has focus.
func (u *tui) keys(ev *tcell.EventKey) *tcell.EventKey {
	if ev.Key() >= tcell.KeyF1 && ev.Key() <= tcell.KeyF6 {
		u.show(int(ev.Key() - tcell.KeyF1))
		return nil
	}
	if ev.Key() == tcell.KeyCtrlC {
		u.quit()
		return nil
	}
	if u.pages.HasPage("modal") {
		return ev
	}
	if _, typing := u.app.GetFocus().(*tview.InputField); typing {
		return ev
	}
	if ev.Key() == tcell.KeyRune {
		switch r := ev.Rune(); {
		case r >= '1' && r <= '6':
			u.show(int(r - '1'))
			return nil
		case r == 'q':
			u.quit()
			return nil
		case r == 't':
			u.toggleTun()
			return nil
		case r == 's':
			u.toggleSysProxy()
			return nil
		}
	}
	return ev
}

func (u *tui) show(i int) {
	if i < 0 || i >= len(tuiPages) {
		return
	}
	u.current = i
	// Switching tabs closes any dialog; SwitchToPage would only hide it.
	u.pages.RemovePage("modal")
	u.pages.SwitchToPage(tuiPages[i].id)
	var b strings.Builder
	for j, p := range tuiPages {
		if j == i {
			fmt.Fprintf(&b, `["%d"][black:#a78bfa] F%d %s [-:-][""] `, j, j+1, p.title)
		} else {
			fmt.Fprintf(&b, `["%d"][#9aa6c4] F%d %s [-][""] `, j, j+1, p.title)
		}
	}
	u.tabs.SetText(b.String())
	switch tuiPages[i].id {
	case "liste":
		u.app.SetFocus(u.table)
	default:
		_, front := u.pages.GetFrontPage()
		u.app.SetFocus(front)
	}
	u.renderFooter()
}

func (u *tui) setMsg(format string, a ...any) {
	u.mu.Lock()
	u.msg = fmt.Sprintf(format, a...)
	u.mu.Unlock()
	// Called from key handlers too, where QueueUpdateDraw would deadlock
	// waiting on the event loop it is running in.
	go u.app.QueueUpdateDraw(u.renderFooter)
}

func (u *tui) renderFooter() {
	u.mu.Lock()
	msg := u.msg
	u.mu.Unlock()
	// Escape: "[t]" etc. would otherwise be read as color tags.
	keys := tview.Escape(tuiPages[u.current].keys)
	u.footer.SetText(fmt.Sprintf("[#e6e9f5]%s[-]\n[#7c88a8]%s · F1–F6 sekmeler · q çıkış[-]", tview.Escape(msg), keys))
}

// ---- data ----

func (u *tui) refreshLoop() {
	for {
		var st cliStatus
		if err := u.c.get("/api/status", &st); err != nil {
			u.setMsg("[!] %v", err)
		} else {
			u.app.QueueUpdateDraw(func() { u.apply(&st) })
		}
		time.Sleep(2 * time.Second)
	}
}

func (u *tui) refreshNow() {
	go func() {
		var st cliStatus
		if u.c.get("/api/status", &st) == nil {
			u.app.QueueUpdateDraw(func() { u.apply(&st) })
		}
	}()
}

func (u *tui) apply(st *cliStatus) {
	now := time.Now()
	u.mu.Lock()
	if !u.lastT.IsZero() && now.After(u.lastT) {
		d := st.Stats.BytesTransferred - u.lastB
		if d < 0 {
			d = 0
		}
		u.rates = append(u.rates, float64(d)/now.Sub(u.lastT).Seconds())
		if len(u.rates) > 60 {
			u.rates = u.rates[1:]
		}
	}
	u.lastB, u.lastT = st.Stats.BytesTransferred, now
	u.st = st
	first := !u.rendered
	u.rendered = true
	u.mu.Unlock()

	u.renderHeader()
	u.renderDash()
	u.renderTable()
	u.busy = true
	if first {
		u.login.GetFormItemByLabel("Kullanıcı adı").(*tview.InputField).SetText(st.Config.Username)
		u.relay.GetFormItemByLabel("Röle adresi (IP:443)").(*tview.InputField).SetText(st.Relay.Server)
		u.relay.GetFormItemByLabel("Sertifika SHA-256").(*tview.InputField).SetText(st.Relay.Fingerprint)
	}
	c := st.Config
	u.network.GetFormItem(0).(*tview.Checkbox).SetChecked(c.WarpShieldEnabled)
	u.network.GetFormItem(1).(*tview.Checkbox).SetChecked(c.TLSFragmentEnabled)
	mode := 0
	if c.TLSFragmentMode == tlsModeSplit {
		mode = 1
	}
	u.network.GetFormItem(2).(*tview.DropDown).SetCurrentOption(mode)
	u.network.GetFormItem(3).(*tview.Checkbox).SetChecked(c.IPConnectMode)
	u.network.GetFormItem(4).(*tview.Checkbox).SetChecked(c.BindToWifi)
	u.busy = false
	hint := "Parola"
	if c.HasPassword {
		hint = "Parola (kayıtlı)"
	}
	u.login.GetFormItem(1).(*tview.InputField).SetLabel(hint + " ")
}

func (u *tui) renderHeader() {
	u.mu.Lock()
	st := u.st
	u.mu.Unlock()
	if st == nil {
		u.header.SetText("[::b]GSB Gateway[::-]  [gray]bağlanıyor…")
		return
	}
	pill := func(on bool, label string) string {
		if on {
			return "[black:#2ee59d] " + label + " [-:-]"
		}
		return "[#ff7a8a::b] " + label + " [-::-]"
	}
	proxy := "proxy seçilmedi"
	if st.Config.ActiveProxyHost != "" {
		proxy = fmt.Sprintf("%s  %s:%d", st.Config.ActiveProxyUni, st.Config.ActiveProxyHost, st.Config.ActiveProxyPort)
	}
	tun := "TUN kapalı"
	if st.Tun.Running {
		tun = "TUN açık" + map[bool]string{true: " · UDP", false: ""}[st.Tun.UDP]
	} else if st.Tun.Starting {
		tun = "TUN açılıyor"
	}
	where := "panel " + u.c.host + ", ayrı çalışıyor: çıkınca açık kalır"
	if u.embedded {
		where = "bu terminalde çalışıyor: çıkınca durur"
	}
	u.header.SetText(fmt.Sprintf("[::b]GSB Gateway[::-] [#7c88a8]· köprü 127.0.0.1:8880 · %s[-]\n%s %s  [#c4b5fd]%s[-]",
		where, pill(st.Tun.Running, tun), pill(st.SysProxy.Enabled, "Sistem proxy "+onOffTR(st.SysProxy.Enabled)), tview.Escape(proxy)))
}

func (u *tui) renderDash() {
	u.mu.Lock()
	st, rates := u.st, append([]float64(nil), u.rates...)
	u.mu.Unlock()
	if st == nil {
		return
	}
	rate := 0.0
	if len(rates) > 0 {
		rate = rates[len(rates)-1]
	}
	var b strings.Builder
	fmt.Fprintf(&b, "[#2ee59d::b]%s/s[-::-]  [#7c88a8]anlık · %d aktif tünel · %d hazır soket · %d istek[-]\n",
		fmtSize(int64(rate)), st.Stats.ActiveConnections, st.Stats.PooledHits, st.Stats.AnonymizedConnects)
	fmt.Fprintf(&b, "[#2ee59d]%s[-]\n\n", sparkline(rates, 60))
	b.WriteString(tview.Escape(statusText(st)))
	if st.Stats.LastSpeedMbps > 0 {
		fmt.Fprintf(&b, "Son hız testi: %.2f Mbps\n", st.Stats.LastSpeedMbps)
	}
	if st.Stats.LastError != "" {
		fmt.Fprintf(&b, "\n[#f8c870]Son hata: %s[-]\n", tview.Escape(st.Stats.LastError))
	}
	u.dash.SetText(b.String())
}

// sparkline draws the last width samples with eighth-blocks.
func sparkline(v []float64, width int) string {
	const bars = "▁▂▃▄▅▆▇█"
	if len(v) > width {
		v = v[len(v)-width:]
	}
	max := 1024.0
	for _, x := range v {
		if x > max {
			max = x
		}
	}
	var b strings.Builder
	b.WriteString(strings.Repeat(" ", width-len(v)))
	r := []rune(bars)
	for _, x := range v {
		b.WriteRune(r[int(x/max*float64(len(r)-1)+0.5)])
	}
	return b.String()
}

func (u *tui) visibleProxies() []ProxyItem {
	u.mu.Lock()
	st := u.st
	u.mu.Unlock()
	if st == nil {
		return nil
	}
	q := strings.ToLower(u.filter.GetText())
	var out []ProxyItem
	for _, p := range st.Proxies {
		if q == "" || strings.Contains(strings.ToLower(p.Uni), q) || strings.Contains(p.Host, q) || strings.Contains(p.IP, q) {
			out = append(out, p)
		}
	}
	return out
}

func (u *tui) renderTable() {
	rows := u.visibleProxies()
	sel, _ := u.table.GetSelection()
	u.table.Clear()
	head := []string{"DURUM", "KURUM", "ADRES", "YANIT", "GECİKME"}
	for i, h := range head {
		u.table.SetCell(0, i, tview.NewTableCell(h).SetTextColor(tcell.NewRGBColor(0x7c, 0x88, 0xa8)).SetSelectable(false))
	}
	for i, p := range rows {
		state, color, text, lat := "bekliyor", tcell.ColorGray, "-", "-"
		if s := p.Scan; s != nil {
			text = s.StatusText
			if s.LatencyMs != nil {
				lat = fmt.Sprintf("%d ms", *s.LatencyMs)
			}
			switch {
			case s.StatusCode == 200:
				state, color = "açık", tcell.NewRGBColor(0x2e, 0xe5, 0x9d)
			case s.TCPOK:
				state, color = strconv.Itoa(s.StatusCode), tcell.NewRGBColor(0xf8, 0xc8, 0x70)
			default:
				state, color = "kapalı", tcell.NewRGBColor(0xff, 0x7a, 0x8a)
			}
		}
		uni := p.Uni
		if p.IsActive {
			uni = "● " + uni
		}
		if p.HasSavedCreds {
			uni += " [kayıtlı]"
		}
		r := i + 1
		u.table.SetCell(r, 0, tview.NewTableCell(state).SetTextColor(color))
		u.table.SetCell(r, 1, tview.NewTableCell(tview.Escape(uni)).SetMaxWidth(44).SetExpansion(1))
		u.table.SetCell(r, 2, tview.NewTableCell(fmt.Sprintf("%s:%d", p.Host, p.Port)).SetTextColor(tcell.NewRGBColor(0xc4, 0xb5, 0xfd)))
		u.table.SetCell(r, 3, tview.NewTableCell(tview.Escape(text)).SetMaxWidth(28))
		u.table.SetCell(r, 4, tview.NewTableCell(lat))
	}
	if sel < 1 {
		sel = 1
	}
	if sel > len(rows) {
		sel = len(rows)
	}
	u.table.Select(sel, 0)
}

// ---- actions (API calls run off the UI goroutine) ----

func (u *tui) call(path string, body any, ok string) {
	go func() {
		var r okReply
		if err := u.c.post(path, body, &r); err != nil {
			u.setMsg("[!] %v", err)
		} else if err := r.err("işlem başarısız"); err != nil {
			u.setMsg("[!] %v", err)
		} else if ok != "" {
			u.setMsg("%s", ok)
		}
		u.refreshNow()
	}()
}

func (u *tui) toggleTun() {
	u.mu.Lock()
	running := u.st != nil && u.st.Tun.Running
	u.mu.Unlock()
	body := map[string]any{"enable": !running}
	if !running && u.embedded && os.Geteuid() != 0 {
		// The password is asked on this terminal: hand it over.
		var r okReply
		var err error
		u.app.Suspend(func() {
			fmt.Fprintln(u.tty, "\nSanal adaptör açılıyor; yönetici parolası istenebilir…")
			corePromptOnTerminal.Store(true)
			defer corePromptOnTerminal.Store(false)
			err = u.c.post("/api/tun/toggle", body, &r)
		})
		switch {
		case err != nil:
			u.setMsg("[!] %v", err)
		case !r.OK:
			u.setMsg("[!] %v", r.err("sanal adaptör açılamadı"))
		default:
			u.setMsg("Sanal adaptör açık: bütün sistem trafiği proxy üzerinden.")
		}
		u.refreshNow()
		return
	}
	u.setMsg("%s", map[bool]string{true: "Sanal adaptör kapatılıyor…", false: "Sanal adaptör açılıyor…"}[running])
	u.call("/api/tun/toggle", body, map[bool]string{true: "Sanal adaptör kapatıldı.", false: "Sanal adaptör açık."}[running])
}

func (u *tui) toggleSysProxy() {
	u.mu.Lock()
	on := u.st != nil && u.st.SysProxy.Enabled
	u.mu.Unlock()
	u.call("/api/sysproxy/toggle", map[string]any{"enable": !on}, "Sistem proxy "+onOffTR(!on)+".")
}

func (u *tui) speedTest() {
	u.setMsg("Hız testi çalışıyor (4 paralel tünel)…")
	go func() {
		var r struct {
			okReply
			Mbps float64 `json:"mbps"`
			Log  string  `json:"log"`
		}
		if err := u.c.post("/api/test/speed", nil, &r); err != nil {
			u.setMsg("[!] %v", err)
		} else if !r.OK {
			u.setMsg("[!] %v", r.err("hız testi başarısız"))
		} else {
			u.setMsg("Hız: %.2f Mbps", r.Mbps)
		}
		u.refreshNow()
	}()
}

func (u *tui) test8888() {
	u.setMsg("8.8.8.8 erişimi sınanıyor…")
	go func() {
		var r struct {
			Diag DiagResult `json:"diag"`
		}
		if err := u.c.post("/api/test/8888", nil, &r); err != nil {
			u.setMsg("[!] %v", err)
		} else if len(r.Diag.Logs) > 0 {
			u.setMsg("%s", r.Diag.Logs[len(r.Diag.Logs)-1])
		}
		u.refreshNow()
	}()
}

func (u *tui) saveLogin() {
	user := u.login.GetFormItemByLabel("Kullanıcı adı").(*tview.InputField).GetText()
	pf := u.login.GetFormItem(1).(*tview.InputField)
	pass := pf.GetText()
	pf.SetText("")
	u.setMsg("Kaydediliyor, proxy ve 8.8.8.8 erişimi sınanıyor…")
	go func() {
		var r struct {
			OK   bool       `json:"ok"`
			Diag DiagResult `json:"diag"`
		}
		if err := u.c.post("/api/proxy/select", map[string]any{"username": user, "password": pass}, &r); err != nil {
			u.setMsg("[!] %v", err)
		} else if len(r.Diag.Logs) > 0 {
			u.setMsg("Kaydedildi. %s", r.Diag.Logs[len(r.Diag.Logs)-1])
		} else {
			u.setMsg("Kaydedildi.")
		}
		u.refreshNow()
	}()
}

func (u *tui) selectProxy(row int) {
	rows := u.visibleProxies()
	if row < 1 || row > len(rows) {
		return
	}
	p := rows[row-1]
	u.setMsg("%s seçiliyor…", p.Uni)
	u.call("/api/proxy/select", map[string]any{"host": p.Host, "port": p.Port, "uni": p.Uni}, "Etkin proxy: "+p.Uni)
}

func (u *tui) scan() {
	u.call("/api/proxy/scan", nil, "Liste taranıyor; sonuçlar birkaç saniyede gelir.")
}

func (u *tui) addProxyDialog() {
	form := tview.NewForm().
		AddInputField("Kurum adı", "", 30, nil, nil).
		AddInputField("IP:Port", "", 24, nil, nil)
	close := func() {
		u.pages.RemovePage("modal")
		u.app.SetFocus(u.table)
	}
	form.AddButton("Ekle", func() {
		uni := form.GetFormItem(0).(*tview.InputField).GetText()
		hp := form.GetFormItem(1).(*tview.InputField).GetText()
		close()
		u.call("/api/proxy/add", map[string]any{"uni": uni, "host_port": hp}, "Eklendi: "+uni)
	}).AddButton("Vazgeç", close)
	form.SetCancelFunc(close)
	form.SetBorder(true).SetTitle(" Proxy ekle ")
	u.pages.AddPage("modal", centered(form, 52, 9), true, true)
	u.app.SetFocus(form)
}

func centered(p tview.Primitive, w, h int) tview.Primitive {
	return tview.NewFlex().
		AddItem(nil, 0, 1, false).
		AddItem(tview.NewFlex().SetDirection(tview.FlexRow).
			AddItem(nil, 0, 1, false).AddItem(p, h, 0, true).AddItem(nil, 0, 1, false), w, 0, true).
		AddItem(nil, 0, 1, false)
}

func (u *tui) applyNetwork() {
	if u.busy {
		return
	}
	f := u.network
	_, mode := f.GetFormItem(2).(*tview.DropDown).GetCurrentOption()
	u.call("/api/warp/toggle", map[string]any{
		"mode":              "shield",
		"enable":            f.GetFormItem(0).(*tview.Checkbox).IsChecked(),
		"tls_fragment":      f.GetFormItem(1).(*tview.Checkbox).IsChecked(),
		"tls_fragment_mode": mode,
		"ip_connect_mode":   f.GetFormItem(3).(*tview.Checkbox).IsChecked(),
	}, "Ağ ayarları kaydedildi.")
}

func (u *tui) applyBindWifi(on bool) {
	if u.busy {
		return
	}
	u.call("/api/wifi/options", map[string]any{"bind_to_wifi": on}, "Wi-Fi adaptör kilidi "+onOffTR(on)+".")
}

func (u *tui) saveRelay() {
	f := u.relay
	tok := f.GetFormItem(1).(*tview.InputField)
	body := map[string]any{
		"server":      f.GetFormItem(0).(*tview.InputField).GetText(),
		"token":       tok.GetText(),
		"fingerprint": f.GetFormItem(2).(*tview.InputField).GetText(),
	}
	tok.SetText("")
	u.call("/api/tun/udpgw", body, "Röle kaydedildi; sanal adaptörü kapatıp açınca UDP röleden geçer.")
}

func (u *tui) testRelay() {
	u.setMsg("Röle sınanıyor…")
	go func() {
		var r struct {
			okReply
			LatencyMs int64 `json:"latency_ms"`
		}
		if err := u.c.post("/api/relay/test", nil, &r); err != nil {
			u.setMsg("[!] %v", err)
		} else if !r.OK {
			u.setMsg("[!] Röle: %v", r.err("ulaşılamadı"))
		} else {
			u.setMsg("Röle çalışıyor (%d ms).", r.LatencyMs)
		}
	}()
}

func (u *tui) exportCode() {
	go func() {
		var r struct {
			okReply
			Code    string `json:"code"`
			PIN     string `json:"pin"`
			Expires int64  `json:"expires"`
		}
		if err := u.c.post("/api/transfer/export", nil, &r); err != nil {
			u.setMsg("[!] %v", err)
			return
		}
		if !r.OK {
			u.setMsg("[!] %v", r.err("kod oluşturulamadı"))
			return
		}
		lines, err := qrLines(r.Code)
		if err != nil {
			u.setMsg("[!] QR: %v", err)
			return
		}
		u.app.QueueUpdateDraw(func() { u.showQR(lines, r.Code, r.PIN, r.Expires) })
		u.setMsg("Aktarım kodu hazır (10 dakika geçerli). Kapatmak için Esc.")
	}()
}

// showQR opens the transfer code in a window sized to the QR, so it is never
// clipped by a panel; the code text below it is the fallback for pasting.
func (u *tui) showQR(lines []string, code, pin string, expires int64) {
	w := len([]rune(lines[0]))
	qrView := tview.NewTextView().SetDynamicColors(true).SetWrap(false).
		SetText("[white:black]" + strings.Join(lines, "\n") + "[-:-]")
	info := tview.NewTextView().SetDynamicColors(true).SetWrap(true).SetText(fmt.Sprintf(
		"PIN: [::b]%s[::-]   %s'e kadar geçerli   [#7c88a8](Esc: kapat)[-]\n[#9aa6c4]Kamera okuyamazsa bu kodu yapıştırın:[-]\n%s",
		pin, time.Unix(expires, 0).Format("15:04"), code))
	infoH := 3 + (len(code)+w-1)/w
	box := tview.NewFlex().SetDirection(tview.FlexRow).
		AddItem(qrView, len(lines), 0, false).
		AddItem(info, infoH, 0, true)
	box.SetBorder(true).SetTitle(" Telefonda: Bilgisayardan aktar → QR'ı okut ")
	box.SetInputCapture(func(ev *tcell.EventKey) *tcell.EventKey {
		if ev.Key() == tcell.KeyEscape || ev.Key() == tcell.KeyEnter || ev.Rune() == 'q' {
			u.pages.RemovePage("modal")
			u.show(u.current)
			return nil
		}
		return ev
	})
	u.pages.AddPage("modal", centered(box, w+2, len(lines)+infoH+2), true, true)
	u.app.SetFocus(box)
}

func (u *tui) importCode() {
	code := u.xferForm.GetFormItemByLabel("Başka cihazın kodu").(*tview.InputField)
	pin := u.xferForm.GetFormItemByLabel("PIN").(*tview.InputField)
	body := map[string]any{"code": code.GetText(), "pin": pin.GetText()}
	pin.SetText("")
	go func() {
		var r struct {
			okReply
			Proxy string `json:"proxy"`
			Uni   string `json:"uni"`
		}
		if err := u.c.post("/api/transfer/import", body, &r); err != nil {
			u.setMsg("[!] %v", err)
		} else if !r.OK {
			u.setMsg("[!] %v", r.err("aktarılamadı"))
		} else {
			u.app.QueueUpdateDraw(func() { code.SetText("") })
			u.mu.Lock()
			u.rendered = false // refill the forms from the new settings
			u.mu.Unlock()
			u.setMsg("Aktarıldı: %s (%s)", r.Uni, r.Proxy)
		}
		u.refreshNow()
	}()
}

func (u *tui) quit() {
	u.mu.Lock()
	running := u.st != nil && u.st.Tun.Running
	u.mu.Unlock()
	if !u.embedded || !running {
		u.app.Stop()
		return
	}
	m := tview.NewModal().
		SetText("gsb-gateway bu terminalde çalışıyor; çıkınca sanal adaptör de kapanır.\nÇıkılsın mı?").
		AddButtons([]string{"Çık", "Vazgeç"}).
		SetDoneFunc(func(i int, _ string) {
			u.pages.RemovePage("modal")
			if i == 0 {
				u.app.Stop()
			} else {
				u.show(u.current)
			}
		})
	u.pages.AddPage("modal", m, true, true)
	u.app.SetFocus(m)
}

// readPassword reads a line from the terminal without echo.
func readPassword(prompt string) (string, error) {
	fmt.Print(prompt)
	b, err := term.ReadPassword(int(os.Stdin.Fd()))
	fmt.Println()
	return string(b), err
}
