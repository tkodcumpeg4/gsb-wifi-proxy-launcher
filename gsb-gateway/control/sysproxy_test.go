package main

import "testing"

func TestSysProxyExitPlan(t *testing.T) {
	ours := SysProxyStatus{Enabled: true, Server: localProxyAddr}
	other := SysProxyStatus{Enabled: true, Server: "10.0.0.5:3128"}
	off := SysProxyStatus{}
	for _, c := range []struct {
		name            string
		st              SysProxyStatus
		flag            bool
		goos            string
		release, resume bool
	}{
		{"ours", ours, true, "windows", true, true},
		{"ours, flag lost", ours, false, "windows", true, true},
		{"another program's proxy", other, true, "windows", false, false},
		{"never enabled", off, false, "windows", false, false},
		{"switched off in Windows Settings", off, true, "windows", true, false},
		{"KDE: status cannot see it", off, true, "linux", true, true},
	} {
		release, resume := sysProxyExitPlan(c.st, c.flag, c.goos)
		if release != c.release || resume != c.resume {
			t.Errorf("%s: got (%v, %v), want (%v, %v)", c.name, release, resume, c.release, c.resume)
		}
	}
}
