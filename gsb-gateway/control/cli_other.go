//go:build !linux || android

package main

// The terminal UI (cli_linux.go) is for the Linux build; Windows runs as a
// tray app and Android inside its own app.

func runSubcommand(name string, args []string) bool { return false }

func headlessDefault() bool { return false }
