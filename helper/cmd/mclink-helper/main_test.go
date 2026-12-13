package main

import (
	"context"
	"io"
	"testing"

	"github.com/tailscale/mclink/helper/internal/invite"
	"github.com/tailscale/tailcat"
	"tailscale.com/types/key"
)

func TestJoinRejectsLegacyAddressBeforeOpeningListener(t *testing.T) {
	legacy := tailcat.ConnInfo{
		ServerPublic: tailcat.NodePublic{NodePublic: key.NewNode().Public()},
		RegionID:     1,
	}
	encoded, err := invite.New(string(legacy.Addr())).Encode()
	if err != nil {
		t.Fatal(err)
	}
	code, err := runJoin(context.Background(), newEventWriter(io.Discard), []string{"--invite", encoded})
	if code != "invalid_invite" || err == nil {
		t.Fatalf("legacy address: got code %q, error %v", code, err)
	}
}
