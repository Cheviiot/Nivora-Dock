package main

import (
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	_ "embed"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"

	"github.com/skip2/go-qrcode"
)

//go:embed access.html
var accessPage []byte

//go:embed access.js
var accessScript []byte

const cookieName = "oc_dock_session"

type access struct {
	mu       sync.Mutex
	sessions map[string]time.Time
	failures []time.Time
	owner    [32]byte
	link     *service
}

func newAccess(secret string) *access {
	return &access{
		sessions: make(map[string]time.Time),
		owner:    sha256.Sum256([]byte(secret)),
		link:     &service{status: status{State: "off"}},
	}
}

func (a *access) matches(value string, expected [32]byte) bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	now := time.Now()
	for len(a.failures) > 0 && now.Sub(a.failures[0]) > time.Minute {
		a.failures = a.failures[1:]
	}
	if len(a.failures) >= 10 {
		return false
	}
	got := sha256.Sum256([]byte(value))
	if subtle.ConstantTimeCompare(got[:], expected[:]) != 1 {
		a.failures = append(a.failures, now)
		return false
	}
	return true
}

func (a *access) issue(w http.ResponseWriter, r *http.Request) {
	a.mu.Lock()
	defer a.mu.Unlock()
	for k, exp := range a.sessions {
		if time.Now().After(exp) {
			delete(a.sessions, k)
		}
	}
	var raw [32]byte
	if _, err := rand.Read(raw[:]); err != nil {
		w.WriteHeader(500)
		return
	}
	token := hex.EncodeToString(raw[:])
	a.sessions[token] = time.Now().Add(12 * time.Hour)
	http.SetCookie(w, &http.Cookie{Name: cookieName, Value: token, Path: "/", HttpOnly: true,
		SameSite: http.SameSiteStrictMode, Secure: r.TLS != nil || r.Header.Get("X-Forwarded-Proto") == "https"})
	w.WriteHeader(204)
}

func (a *access) valid(r *http.Request, revoke bool) bool {
	c, err := r.Cookie(cookieName)
	if err != nil {
		return false
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	exp := a.sessions[c.Value]
	if revoke {
		delete(a.sessions, c.Value)
	}
	return time.Now().Before(exp)
}

func posted(r *http.Request) bool {
	return r.Method == "POST" && r.Header.Get("Origin") != "" && r.Header.Get("Content-Type") == "application/json"
}

func accessUI(w http.ResponseWriter, r *http.Request) {
	if r.Method != "GET" {
		w.WriteHeader(401)
		return
	}
	switch r.URL.Path {
	case "/", "/_settings":
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Write(accessPage)
	case "/_access.js":
		w.Header().Set("Content-Type", "application/javascript")
		w.Write(accessScript)
	default:
		if r.Header.Get("Sec-Fetch-Mode") == "navigate" {
			http.Redirect(w, r, "/", 303)
			return
		}
		w.WriteHeader(401)
	}
}

func (a *access) login(w http.ResponseWriter, r *http.Request, secret string) {
	var input struct{ Password string }
	if !posted(r) || json.NewDecoder(http.MaxBytesReader(w, r.Body, 4096)).Decode(&input) != nil ||
		!a.matches(input.Password, sha256.Sum256([]byte(secret))) {
		w.WriteHeader(401)
		return
	}
	a.issue(w, r)
}

var local = &http.Client{
	Timeout:       12 * time.Second,
	Transport:     &http.Transport{},
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
}

func (a *access) settings(w http.ResponseWriter, r *http.Request, secret string) {
	if !posted(r) {
		w.WriteHeader(403)
		return
	}
	var in struct{ Action, Name string }
	if json.NewDecoder(http.MaxBytesReader(w, r.Body, 1024)).Decode(&in) != nil {
		w.WriteHeader(400)
		return
	}
	action := in.Action
	switch action {
	case "logout":
		a.valid(r, true)
		http.SetCookie(w, &http.Cookie{Name: cookieName, Path: "/", MaxAge: -1, HttpOnly: true})
		w.WriteHeader(204)
		return
	case "pair":
		action = "status"
	case "status", "enable", "disable":
	default:
		w.WriteHeader(400)
		return
	}
	st, err := a.link.command(action, in.Name)
	if err != nil {
		w.WriteHeader(409)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	if in.Action != "pair" {
		json.NewEncoder(w).Encode(st)
		return
	}
	u, err := url.Parse(st.URL)
	if st.State != "ready" || err != nil || u.Scheme != "https" || !strings.HasSuffix(u.Host, ".ts.net") {
		w.WriteHeader(409)
		return
	}
	req, _ := http.NewRequestWithContext(r.Context(), "POST", "http://"+backend+"/api/pair", nil)
	req.SetBasicAuth("opencode", secret)
	pair, err := local.Do(req)
	if err != nil {
		w.WriteHeader(502)
		return
	}
	defer pair.Body.Close()
	var result struct {
		Code    string
		Expires int `json:"expires_in"`
	}
	if pair.StatusCode != 200 || json.NewDecoder(pair.Body).Decode(&result) != nil || result.Code == "" {
		w.WriteHeader(502)
		return
	}
	link := st.URL + "/auth/connect/" + url.PathEscape(result.Code)
	png, err := qrcode.Encode(link, qrcode.Medium, 256)
	if err != nil {
		w.WriteHeader(500)
		return
	}
	json.NewEncoder(w).Encode(map[string]any{"link": link, "seconds": result.Expires, "png": png})
}
