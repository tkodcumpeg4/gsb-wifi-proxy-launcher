package main

// force_tun exists for Windows (see forcetun_linux.go). macOS routes purely
// by the table as well: gsb-core's 0.0.0.0/1 + 128.0.0.0/1 routes beat the
// uplink's default route, so there is nothing to force.

func applyForceTun(ifIndex uint32) {}

func clearForceTun() {}
