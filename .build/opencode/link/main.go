// A separate process and filesystem own the node keys. Only the network
// namespace is shared with OpenCode. No Docker socket, TUN or host ports.
package main

import (
	"context"
	"crypto/sha256"
	"crypto/tls"
	"crypto/subtle"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"

	"tailscale.com/tsnet"
)

type status struct {
	State string
	Name  string
	URL   string
	Login string
}

type service struct {
	sync.Mutex
	file   string
	cancel context.CancelFunc
	done   chan struct{}
	status
}

var validName = regexp.MustCompile("^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$")

func (s *service) set(st status) {
	s.Lock()
	s.status = st
	s.Unlock()
}

func (s *service) run(ctx context.Context, name string) {
	defer close(s.done)
	silent := func(string, ...any) {}
	node := &tsnet.Server{Dir: filepath.Dir(s.file), Hostname: name, Logf: silent, UserLogf: silent}
	fail := func() { s.set(status{Name: name, State: "error"}) }
	lc, err := node.LocalClient()
	if err != nil {
		fail()
		return
	}
	defer node.Close()
	tick := time.NewTicker(2 * time.Second)
	defer tick.Stop()
	var server *http.Server
	for {
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
		}
		st, err := lc.Status(ctx)
		if err != nil {
			fail()
			continue
		}
		if st.BackendState != "Running" {
			s.set(status{Name: name, State: st.BackendState, Login: st.AuthURL})
			continue
		}
		if st.CurrentTailnet == nil || !st.CurrentTailnet.MagicDNSEnabled || len(st.CertDomains) == 0 {
			s.set(status{Name: name, State: "certificates"})
			continue
		}
		host := st.CertDomains[0]
		if server == nil {
			ln, err := node.Listen("tcp", ":443")
			if err != nil {
				fail()
				return
			}
			target, _ := url.Parse("http://127.0.0.1:4097")
			// Preserve the client's own credentials, pairing and WebSockets.
			proxy := httputil.NewSingleHostReverseProxy(target)
			proxy.Transport = &http.Transport{DisableCompression: true}
			server = &http.Server{Handler: proxy, ReadHeaderTimeout: 15 * time.Second}
			defer server.Close()
			server.TLSConfig = &tls.Config{MinVersion: tls.VersionTLS12, GetCertificate: lc.GetCertificate}
			go func() {
				if err := server.ServeTLS(ln, "", ""); err != nil && err != http.ErrServerClosed {
					fail()
				}
			}()
		}
		s.set(status{Name: name, State: "ready", URL: "https://" + host})
	}
}

func (s *service) enable(name string) error {
	if s.cancel != nil || !validName.MatchString(name) {
		return fmt.Errorf("invalid node or already enabled")
	}
	if err := os.WriteFile(s.file, []byte(name), 0600); err != nil {
		return err
	}
	ctx, cancel := context.WithCancel(context.Background())
	s.cancel = cancel
	s.done = make(chan struct{})
	s.set(status{State: "starting", Name: name})
	go s.run(ctx, name)
	return nil
}

func (s *service) disable() error {
	if err := os.Remove(s.file); err != nil && !os.IsNotExist(err) {
		return err
	}
	if s.cancel != nil {
		s.cancel()
		<-s.done
		s.cancel = nil
	}
	s.set(status{State: "off"})
	return nil
}

func (s *service) control(token string) http.Handler {
	var actions sync.Mutex
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != "POST" || r.Header.Get("Origin") != "" || subtle.ConstantTimeCompare([]byte(r.Header.Get("Authorization")), []byte(token)) != 1 {
			w.WriteHeader(403)
			return
		}
		actions.Lock()
		defer actions.Unlock()
		var err error
		switch r.URL.Path {
		case "/enable":
			err = s.enable(r.URL.Query().Get("name"))
		case "/disable":
			err = s.disable()
		case "/status":
		default:
			w.WriteHeader(404)
			return
		}
		if err != nil {
			w.WriteHeader(409)
			return
		}
		s.Lock()
		defer s.Unlock()
		json.NewEncoder(w).Encode(s.status)
	})
}

func main() {
	key := os.Getenv("SETUP_KEY")
	if len(key) < 16 {
		log.Fatal("missing link key")
	}
	os.Unsetenv("SETUP_KEY")
	dir := os.Getenv("LINK_DIR")
	if dir == "" {
		dir = "/var/lib/opencode-link"
	}
	s := &service{file: filepath.Join(dir, "enabled"), status: status{State: "off"}}
	if data, err := os.ReadFile(s.file); err == nil {
		if err := s.enable(strings.TrimSpace(string(data))); err != nil {
			log.Fatal(err)
		}
	}
	token := fmt.Sprintf("Bearer %x", sha256.Sum256([]byte("link-v1:"+key)))
	srv := &http.Server{Addr: "127.0.0.1:4099", Handler: s.control(token), ReadHeaderTimeout: 5 * time.Second}
	log.Fatal(srv.ListenAndServe())
}
