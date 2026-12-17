// The local UI and remote native API use separate authentication paths.
package main

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"crypto/sha256"
	_ "embed"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"
	"unicode/utf8"
)

//go:embed setup.html
var page []byte

const backend = "127.0.0.1:4097"

func gatewayIP() string {
	data, err := os.ReadFile("/proc/net/route")
	if err != nil {
		return ""
	}
	for _, line := range strings.Split(string(data), "\n") {
		f := strings.Fields(line)
		if len(f) < 8 || f[1] != "00000000" || f[7] != "00000000" {
			continue
		}
		b, err := hex.DecodeString(f[2])
		if err == nil && len(b) == 4 {
			binary.BigEndian.PutUint32(b, binary.LittleEndian.Uint32(b))
			return net.IP(b).String()
		}
	}
	return ""
}

func trusted(peer, gateway string) bool {
	ip, _, err := net.SplitHostPort(peer)
	if err != nil {
		return false
	}
	if ip == "127.0.0.1" || ip == gateway {
		return true
	}
	// Older Umbrel releases use a dedicated Compose proxy.
	addresses, _ := net.LookupHost("nivora-opencode_app_proxy_1")
	for _, addr := range addresses {
		if addr == ip {
			return true
		}
	}
	return false
}

type state struct {
	path string
	key  cipher.AEAD
}

func (s state) load() (string, error) {
	data, err := os.ReadFile(s.path)
	if errors.Is(err, os.ErrNotExist) {
		return "", nil
	}
	if err != nil {
		return "", err
	}
	n := s.key.NonceSize()
	if len(data) <= n {
		return "", errors.New("invalid setup file")
	}
	plain, err := s.key.Open(nil, data[:n], data[n:], nil)
	return string(plain), err
}

func (s state) save(password string) error {
	nonce := make([]byte, s.key.NonceSize())
	if _, err := rand.Read(nonce); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(filepath.Dir(s.path), ".setup-*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	defer tmp.Close()
	if _, err = tmp.Write(s.key.Seal(nonce, nonce, []byte(password), nil)); err != nil {
		return err
	}
	if err = tmp.Sync(); err != nil {
		return err
	}
	// Atomic first writer wins, including across simultaneous starts.
	return os.Link(tmp.Name(), s.path)
}

func launch(password string) http.Handler {
	cmd := exec.Command("opencode", "serve", "--hostname", "127.0.0.1", "--port", "4097")
	cmd.Env = append(os.Environ(), "OPENCODE_PASSWORD="+password)
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if err := cmd.Start(); err != nil {
		log.Fatal(err)
	}
	go func() { cmd.Wait(); log.Fatal("OpenCode stopped") }()
	client := http.Client{Timeout: time.Second}
	for i := 0; i < 80; i++ {
		req, _ := http.NewRequest("GET", "http://"+backend+"/api/info", nil)
		req.SetBasicAuth("opencode", password)
		resp, err := client.Do(req)
		if err == nil {
			resp.Body.Close()
			if resp.StatusCode == 200 {
				return &httputil.ReverseProxy{Rewrite: func(p *httputil.ProxyRequest) {
					p.Out.URL.Scheme = "http"
					p.Out.URL.Host = backend
					p.Out.Host = p.In.Host
					p.Out.Header.Del("Cookie")
					p.Out.SetBasicAuth("opencode", password)
				}}
			}
		}
		time.Sleep(250 * time.Millisecond)
	}
	log.Fatal("OpenCode readiness check failed")
	return nil
}

func handler(store state, prefs preferences, gateway string, start func(string) http.Handler, auth *access) http.Handler {
	password, err := store.load()
	if err != nil {
		log.Fatal("cannot read encrypted server password")
	}
	var proxy http.Handler
	pending, err := prefs.needsChoice()
	if err != nil {
		log.Fatal("cannot read global instructions")
	}
	if password != "" && !pending {
		proxy = start(password)
	}
	var mu sync.Mutex
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !trusted(r.RemoteAddr, gateway) {
			w.WriteHeader(403)
			return
		}
		origin := r.Header.Get("Origin")
		if origin != "" {
			u, err := url.Parse(origin)
			if err != nil || (u.Scheme != "http" && u.Scheme != "https") || !strings.EqualFold(u.Host, r.Host) {
				w.WriteHeader(403)
				return
			}
		}
		if r.Header.Get("Sec-Fetch-Site") == "cross-site" && r.Header.Get("Sec-Fetch-Mode") != "navigate" {
			w.WriteHeader(403)
			return
		}
		mu.Lock()
		active, current := proxy, password
		mu.Unlock()
		path := r.URL.Path
		signed := auth.valid(r, false)
		if signed && active != nil && path != "/_settings" && path != "/_access.js" && path != "/_setup" && path != "/_setup/options" {
			active.ServeHTTP(w, r)
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Content-Security-Policy", "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:; frame-ancestors 'none'; form-action 'none'")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.Header().Set("Referrer-Policy", "no-referrer")
		if current != "" && !signed {
			if path == "/_login" {
				auth.login(w, r, current)
			} else {
				accessUI(w, r)
			}
			return
		}
		if active != nil && (path == "/_settings" || path == "/_access.js") {
			if path == "/_settings" && r.Method == "POST" {
				auth.settings(w, r, current)
			} else {
				accessUI(w, r)
			}
			return
		}
		if r.URL.Path == "/_setup" {
			if active != nil {
				w.WriteHeader(409)
				return
			}
			if r.Method != "POST" || origin == "" || r.Header.Get("Content-Type") != "application/json" {
				w.WriteHeader(403)
				return
			}
			var input struct{ Password, Confirm, Profile, Rules, Owner string }
			body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 160<<10))
			if err != nil || json.Unmarshal(body, &input) != nil || (current == "" && (input.Password != input.Confirm ||
				utf8.RuneCountInString(input.Password) < 12 || len(input.Password) > 256 ||
				strings.ContainsAny(input.Password, "\x00\r\n") || strings.TrimSpace(input.Password) == "")) {
				w.WriteHeader(400)
				return
			}
			if current == "" && !auth.matches(input.Owner, auth.owner) {
				w.WriteHeader(401)
				return
			}
			mu.Lock()
			defer mu.Unlock()
			if proxy != nil {
				w.WriteHeader(409)
				return
			}
			if err := prefs.apply(input.Profile, input.Rules); err != nil {
				switch err {
				case invalidRules:
					w.WriteHeader(422)
				case changedRules:
					w.WriteHeader(412)
				default:
					w.WriteHeader(500)
				}
				return
			}
			if err := os.WriteFile(prefs.marker, []byte("1"), 0600); err != nil {
				w.WriteHeader(500)
				return
			}
			secret := password
			if secret == "" {
				secret = input.Password
				if err := store.save(secret); err != nil {
					w.WriteHeader(500)
					return
				}
			}
			password = secret
			proxy = start(secret)
			auth.issue(w, r)
			return
		}
		if r.Method != "GET" {
			w.WriteHeader(405)
			return
		}
		switch r.URL.Path {
		case "/":
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			w.Write(page)
		case "/_setup/options":
			if active != nil {
				w.WriteHeader(404)
				return
			}
			mode, err := prefs.status()
			if err != nil {
				w.WriteHeader(500)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			json.NewEncoder(w).Encode(map[string]any{
				"configured": current != "",
				"current":    mode,
				"basic":      basic,
				"legacy":     prefs.legacy,
			})
		case "/_setup.js":
			w.Header().Set("Content-Type", "application/javascript")
			w.Write(script)
		default:
			w.WriteHeader(404)
		}
	})
}

//go:embed setup.js
var script []byte

func main() {
	secret := os.Getenv("SETUP_KEY")
	if len(secret) < 16 {
		log.Fatal("missing Umbrel setup key")
	}
	os.Unsetenv("SETUP_KEY")
	key := sha256.Sum256([]byte("opencode-setup-v1:" + secret))
	block, _ := aes.NewCipher(key[:])
	aead, _ := cipher.NewGCM(block)
	dir := filepath.Join(os.Getenv("HOME"), ".local", "state", "opencode-setup")
	if err := os.MkdirAll(dir, 0700); err != nil {
		log.Fatal(err)
	}
	legacy, err := os.ReadFile("/opt/nivora/AGENTS.md")
	if err != nil || len(legacy) == 0 {
		log.Fatal("missing bundled instructions")
	}
	prefs := preferences{
		path:   filepath.Join(os.Getenv("HOME"), ".config", "opencode", "AGENTS.md"),
		legacy: string(legacy),
		marker: filepath.Join(dir, "rules-v1"),
	}
	auth := newAccess(secret)
	auth.link.init(dir, secret)
	start := func(password string) http.Handler {
		proxy := launch(password)
		auth.link.resume()
		return proxy
	}
	h := handler(state{filepath.Join(dir, "server.enc"), aead}, prefs, gatewayIP(), start, auth)
	server := http.Server{Addr: "0.0.0.0:4096", Handler: h, ReadHeaderTimeout: 10 * time.Second, IdleTimeout: 90 * time.Second}
	fmt.Println("OpenCode gateway ready")
	log.Fatal(server.ListenAndServe())
}
