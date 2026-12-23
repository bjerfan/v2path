package tls

import (
	"crypto/tls"
	"crypto/x509"
	"net/http/httptest"
	"testing"
	"time"
)

func TestV2PathPeer(t *testing.T) {
	server := httptest.NewTLSServer(nil)
	defer server.Close()
	leaf := server.Certificate()
	roots := x509.NewCertPool()
	roots.AddCert(leaf)
	for _, test := range []struct {
		name  string
		names []string
		roots *x509.CertPool
		now   time.Time
		want  bool
	}{
		{"split", []string{"example.com"}, roots, time.Now(), true},
		{"second", []string{"bad.test", "example.com"}, roots, time.Now(), true},
		{"wrong", []string{"bad.test"}, roots, time.Now(), false},
		{"unknown CA", []string{"example.com"}, x509.NewCertPool(), time.Now(), false},
		{"expired", []string{"example.com"}, roots, leaf.NotAfter.Add(time.Hour), false},
	} {
		t.Run(test.name, func(t *testing.T) {
			cfg := &tls.Config{ServerName: "sni.test", RootCAs: test.roots, Time: func() time.Time { return test.now }}
			if err := VerifyPeerNames(&STDClientConfig{config: cfg}, test.names); err != nil {
				t.Fatal(err)
			}
			conn, err := tls.Dial("tcp", server.Listener.Addr().String(), cfg)
			if conn != nil {
				defer conn.Close()
				if conn.ConnectionState().ServerName != "sni.test" {
					t.Fatal("SNI changed")
				}
			}
			if (err == nil) != test.want {
				t.Fatalf("unexpected handshake: %v", err)
			}
		})
	}
	if VerifyPeerNames(&STDClientConfig{config: &tls.Config{ServerName: "sni.test", InsecureSkipVerify: true}}, []string{"example.com"}) == nil {
		t.Fatal("insecure configuration accepted")
	}
}
