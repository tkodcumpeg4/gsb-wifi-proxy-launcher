package main

import "syscall"

func setSockBuffers(fd uintptr, size int) {
	syscall.SetsockoptInt(int(fd), syscall.SOL_SOCKET, syscall.SO_RCVBUF, size)
	syscall.SetsockoptInt(int(fd), syscall.SOL_SOCKET, syscall.SO_SNDBUF, size)
}

// bindSockToIf scopes a socket to one interface (IP_BOUND_IF), so it leaves
// through the uplink's own default route even while gsb-core's 0.0.0.0/1
// routes own the table. Linux gets the same from gsb-core's source rule and
// Windows from its strong host model; on macOS binding the source address
// alone is not a promise.
func bindSockToIf(fd uintptr, ifIndex uint32) {
	if ifIndex != 0 {
		syscall.SetsockoptInt(int(fd), syscall.IPPROTO_IP, syscall.IP_BOUND_IF, int(ifIndex))
	}
}
