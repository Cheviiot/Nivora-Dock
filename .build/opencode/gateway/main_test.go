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
	launches := 0
	start := func(password string) http.Handler {
		launches++
		if password != "this is a test" {
			t.Fatal("password mismatch")
		}
		return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(202) })
	}
	h := handler(s, "192.0.2.1", start)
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
		res := httptest.NewRecorder()
		h.ServeHTTP(res, req)
		if res.Code != want {
			t.Fatalf("%s got %d want %d", path, res.Code, want)
		}
	}
	origin := "http://umbrel.local:14096"
	valid := `{"password":"this is a test","confirm":"this is a test"}`
	check("/", "", "", 200)
	check("/api/info", "", "", 404)
	check("/_setup", "", valid, 403)
	check("/_setup", "http://other.local", valid, 403)
	check("/_setup", origin, `{"password":"test","confirm":"test"}`, 400)
	check("/_setup", origin, `{"password":"this is a test","confirm":"no"}`, 400)
	check("/_setup", origin, valid, 204)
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
	h = handler(s, "192.0.2.1", start)
	check("/", "", "", 202)
	if launches != 2 {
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
