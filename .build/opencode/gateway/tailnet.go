package main

import (
	"context"
	"crypto/tls"
	"fmt"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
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
	actions sync.Mutex
	store   *nodeStore
	file    string
	cancel  context.CancelFunc
	done    chan struct{}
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
	node := &tsnet.Server{Store: s.store, Dir: filepath.Dir(s.file), Hostname: name, Logf: silent, UserLogf: silent}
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
			target, _ := url.Parse("http://" + backend)
			// Preserve the client's own credentials, pairing and WebSockets.
			proxy := httputil.NewSingleHostReverseProxy(target)
			proxy.Transport = &http.Transport{DisableCompression: true}
			server = &http.Server{Handler: proxy, ReadHeaderTimeout: 15 * time.Second, IdleTimeout: 90 * time.Second}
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

func (s *service) command(action, name string) (status, error) {
	s.actions.Lock()
	defer s.actions.Unlock()
	var err error
	switch action {
	case "enable":
		err = s.enable(name)
	case "disable":
		err = s.disable()
	case "status":
	default:
		err = fmt.Errorf("unknown action")
	}
	s.Lock()
	defer s.Unlock()
	return s.status, err
}
