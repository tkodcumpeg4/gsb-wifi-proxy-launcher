package main

import "syscall"

func setSockBuffers(fd uintptr, size int) {
	syscall.SetsockoptInt(int(fd), syscall.SOL_SOCKET, syscall.SO_RCVBUF, size)
	syscall.SetsockoptInt(int(fd), syscall.SOL_SOCKET, syscall.SO_SNDBUF, size)
}

// bindSockToIf is for macOS; on Linux gsb-core's source rule (pin_source)
// already sends sockets bound to the Wi-Fi address out of the Wi-Fi.
func bindSockToIf(fd uintptr, ifIndex uint32) {}
