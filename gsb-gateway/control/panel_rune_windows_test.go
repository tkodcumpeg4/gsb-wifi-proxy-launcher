package main

import (
	"testing"
	"time"
)

func TestFlyoutClick(t *testing.T) {
	for _, c := range []struct {
		running   bool
		sinceExit time.Duration
		want      flyoutAction
	}{
		{true, time.Hour, flyoutClose},
		{true, 0, flyoutClose},
		{false, 0, flyoutIgnore},
		{false, 399 * time.Millisecond, flyoutIgnore},
		{false, 400 * time.Millisecond, flyoutOpen},
		{false, time.Since(time.Time{}), flyoutOpen}, // never opened yet
	} {
		if got := flyoutClick(c.running, c.sinceExit); got != c.want {
			t.Errorf("flyoutClick(%v, %v) = %v, want %v", c.running, c.sinceExit, got, c.want)
		}
	}
}
