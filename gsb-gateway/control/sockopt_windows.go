package main

import "syscall"

func setSockBuffers(fd uintptr, size int) {
	h := syscall.Handle(fd)
	syscall.SetsockoptInt(h, syscall.SOL_SOCKET, syscall.SO_RCVBUF, size)
	syscall.SetsockoptInt(h, syscall.SOL_SOCKET, syscall.SO_SNDBUF, size)
}

// bindSockToIf is for macOS; Windows sends a socket bound to the Wi-Fi
// address out of the Wi-Fi by itself.
func bindSockToIf(fd uintptr, ifIndex uint32) {}
