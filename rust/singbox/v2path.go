// V2Path modification for sing-box 1.14.8 (GPL-3.0-or-later).
package tls

import (
	"crypto/tls"
	"errors"
	"strings"
)

// VerifyPeerNames changes only the DNS identity used for chain verification.
// The original ServerName remains on the ClientHello.
func VerifyPeerNames(config Config, names []string) error {
	client, ok := config.(*STDClientConfig)
	if !ok || len(names) == 0 {
		return errors.New("peer names require Go TLS and at least one name")
	}
	c := client.config
	if c.InsecureSkipVerify || c.VerifyConnection != nil || c.VerifyPeerCertificate != nil || c.ServerName == "" {
		return errors.New("peer names require ordinary verified TLS with server_name")
	}
	for _, name := range names {
		if name == "" || strings.ContainsAny(name, " \t\r\n*,/\x00") {
			return errors.New("invalid peer certificate name")
		}
	}
	roots, clock := c.RootCAs, c.Time
	// Go couples SNI to its default identity check. Replace that check with
	// full x509 verification for each allowed name, including resumed sessions.
	c.VerifyConnection = func(state tls.ConnectionState) error {
		var last error
		for _, name := range names {
			last = verifySystemTLSPeer(roots, name, clock, state.PeerCertificates)
			if last == nil {
				return nil
			}
		}
		return last
	}
	c.InsecureSkipVerify = true
	return nil
}
