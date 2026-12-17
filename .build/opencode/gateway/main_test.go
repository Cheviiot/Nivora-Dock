package main

import (
	"crypto/aes"
	"crypto/cipher"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
)

func TestSetup(t *testing.T) {
	block, _ := aes.NewCipher(make([]byte, 32))
	key, _ := cipher.NewGCM(block)
	s := state{t.TempDir() + "/server.enc", key}
	prefs := preferences{s.path + ".md", "old rules", s.path + ".marker"}
	launches := 0
	start := func(password string) http.Handler {
		launches++
		if password != "this is a test" {
			t.Fatal("password mismatch")
		}
		return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(202) })
	}
	auth := newAccess("initial-code")
	h := handler(s, prefs, "192.0.2.1", start, auth)
	var cookie *http.Cookie
	check := func(path, origin, data string, want int) {
		t.Helper()
		method := "GET"
		if data != "" {
			method = "POST"
		}
		req := httptest.NewRequest(method, "http://umbrel.local:14096"+path, strings.NewReader(data))
		req.RemoteAddr = "192.0.2.1:1234"
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Origin", origin)
		if cookie != nil {
			req.AddCookie(cookie)
		}
		res := httptest.NewRecorder()
		h.ServeHTTP(res, req)
		if cookies := res.Result().Cookies(); len(cookies) > 0 {
			cookie = cookies[0]
		}
		if res.Code != want {
			t.Fatalf("%s got %d want %d", path, res.Code, want)
		}
	}
	origin := "http://umbrel.local:14096"
	valid := `{"profile":"none","password":"this is a test","confirm":"this is a test"}`
	check("/", "", "", 200)
	check("/api/info", "", "", 404)
	check("/_setup", "", valid, 403)
	check("/_setup", "http://other.local", valid, 403)
	check("/_setup", origin, `{"password":"test","confirm":"test"}`, 400)
	check("/_setup", origin, `{"password":"this is a test","confirm":"no"}`, 400)
	check("/_setup", origin, valid, 401)
	valid = `{"owner":"initial-code","profile":"none","password":"this is a test","confirm":"this is a test"}`
	check("/_setup", origin, valid, 204)
	check("/_settings", origin, `{"action":"status"}`, 200)
	check("/_settings", origin, `{"action":"logout"}`, 204)
	check("/api/info", "", "", 401)
	check("/_settings", origin, `{"action":"enable"}`, 401)
	check("/_login", origin, `{"password":"wrong"}`, 401)
	login := `{"password":"this is a test"}`
	check("/_login", "", login, 401)
	check("/_login", origin, login, 204)
	check("/_setup", origin, valid, 409)
	check("/api/info", "", "", 202)
	check("/api/info", "https://other.local", "", 403)
	raw, err := os.ReadFile(s.path)
	if err != nil || strings.Contains(string(raw), "this is a test") {
		t.Fatal("secret storage")
	}
	if err = s.save("new"); err == nil {
		t.Fatal("overwritten")
	}
	auth = newAccess("initial-code")
	h = handler(s, prefs, "192.0.2.1", start, auth)
	check("/api/info", "", "", 401)
	check("/_login", origin, login, 204)
	check("/", "", "", 202)
	if err := os.Remove(prefs.marker); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(prefs.path, []byte(prefs.legacy), 0600); err != nil {
		t.Fatal(err)
	}
	auth = newAccess("initial-code")
	h = handler(s, prefs, "192.0.2.1", start, auth)
	check("/api/info", "", "", 401)
	check("/_login", origin, login, 204)
	check("/", "", "", 200)
	check("/_setup/options", "", "", 200)
	check("/_setup", origin, `{"profile":"legacy"}`, 204)
	auth = newAccess("initial-code")
	h = handler(s, prefs, "192.0.2.1", start, auth)
	check("/api/info", "", "", 401)
	check("/_login", origin, login, 204)
	check("/", "", "", 202)
	if launches != 4 {
		t.Fatal("startup count")
	}
	raw[len(raw)-1] ^= 1
	if err = os.WriteFile(s.path, raw, 0600); err != nil {
		t.Fatal(err)
	}
	if _, err = s.load(); err == nil {
		t.Fatal("tampered ciphertext accepted")
	}
}

func TestRuleChoices(t *testing.T) {
	dir := t.TempDir()
	p := preferences{dir + "/AGENTS.md", "legacy", dir + "/marker"}
	for _, tc := range []struct{ mode, text string }{
		{"none", ""}, {"legacy", "legacy"}, {"basic", basic}, {"custom", "my instructions"},
	} {
		if err := os.WriteFile(p.path, []byte(p.legacy), 0600); err != nil {
			t.Fatal(err)
		}
		if pending, err := p.needsChoice(); !pending || err != nil {
			t.Fatal("legacy upgrade not detected")
		}
		if err := p.apply(tc.mode, "my instructions"); err != nil {
			t.Fatal(err)
		}
		data, err := os.ReadFile(p.path)
		if string(data) != tc.text || (tc.mode == "none" && !os.IsNotExist(err)) {
			t.Fatal(tc.mode)
		}
	}
	for _, mode := range []string{"none", "legacy", "basic", "custom"} {
		if p.apply(mode, "replacement") != changedRules {
			t.Fatal("existing instructions replaced")
		}
	}
	if pending, err := p.needsChoice(); pending || err != nil {
		t.Fatal("custom rules triggered wizard")
	}
	if err := p.apply("keep", ""); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(p.path); err != nil {
		t.Fatal(err)
	}
	for _, bad := range []string{" ", "a\x00b", strings.Repeat("x", 32769)} {
		if p.apply("custom", bad) != invalidRules {
			t.Fatal("accepted invalid instructions")
		}
	}
}

func TestPrivateNode(t *testing.T) {
	dir := t.TempDir()
	a := newAccess("installation")
	a.link.init(dir, "installation")
	if _, err := a.link.command("enable", "bad.name"); err == nil {
		t.Fatal("invalid node name")
	}
	if st, err := a.link.command("status", ""); err != nil || st.State != "off" {
		t.Fatal("network must default off")
	}
	store := a.link.store
	if err := store.WriteState("key", []byte("network-secret")); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(store.path("key"))
	if err != nil || strings.Contains(string(data), "network-secret") {
		t.Fatal("node key stored in clear")
	}
	b := newAccess("installation")
	b.link.init(dir, "installation")
	data, err = b.link.store.ReadState("key")
	if err != nil || string(data) != "network-secret" {
		t.Fatal("lost node state")
	}
	if err := store.WriteState("key", nil); err != nil {
		t.Fatal(err)
	}
	if _, err := store.ReadState("key"); err == nil {
		t.Fatal("node state not deleted")
	}
}
