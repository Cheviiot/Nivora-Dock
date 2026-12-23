// A narrow, single-desktop reverse proxy for the upstream web client.
package main

import (
 "bytes"
 "encoding/json"
 "io"
 "log"
 "net/http"
 "net/http/httputil"
 "net/url"
 "os"
 "path"
 "strings"
 "time"
)

type tokenRequest struct {
 ContentType string `json:"content_type"`
 Protocol string `json:"protocol"`
 Destination string `json:"destination"`
 SessionID string `json:"session_id"`
 Lifetime uint64 `json:"lifetime"`
}

func handler(upstream *url.URL, desktop string) http.Handler {
 proxy := httputil.NewSingleHostReverseProxy(upstream)
 return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
  p := r.URL.Path
  // Do not forward encoded or noncanonical API paths.
  if r.URL.RawPath != "" || (p != "/" && path.Clean(p) != strings.TrimSuffix(p, "/")) {
   http.Error(w,"Invalid path",http.StatusBadRequest); return
  }
  switch {
  case p == "/" || p == "/jet/webapp/client" || strings.HasPrefix(p,"/jet/webapp/client/"):
   if r.Method != http.MethodGet && r.Method != http.MethodHead { http.Error(w,"Method not allowed",405); return }
  case p == "/jet/webapp/app-token":
   if r.Method != http.MethodPost { http.Error(w,"Method not allowed",405); return }
   r.Body = http.MaxBytesReader(w,r.Body,16384)
  case p == "/jet/webapp/session-token":
   if r.Method != http.MethodPost { http.Error(w,"Method not allowed",405); return }
   var t tokenRequest
   d := json.NewDecoder(http.MaxBytesReader(w,r.Body,8192))
   d.DisallowUnknownFields()
   if d.Decode(&t) != nil || d.Decode(new(any)) != io.EOF ||
    t.ContentType != "ASSOCIATION" || t.Protocol != "rdp" ||
    (t.Destination != desktop && t.Destination != "tcp://"+desktop) ||
    t.SessionID == "" || t.Lifetime == 0 || t.Lifetime > 120 {
     http.Error(w,"Only the local Ubuntu desktop is allowed",403); return
   }
   // Re-encode the checked fields; no duplicate JSON keys or alternative
   // destinations are forwarded to the signer.
   t.Destination = "tcp://"+desktop
   body, _ := json.Marshal(t)
   r.Body = io.NopCloser(bytes.NewReader(body))
   r.ContentLength = int64(len(body))
   r.Header.Set("Content-Type","application/json")
  case p == "/jet/rdp":
   if r.Method != http.MethodGet || !strings.EqualFold(r.Header.Get("Upgrade"),"websocket") {
    http.Error(w,"WebSocket required",400); return
   }
  default:
   http.NotFound(w,r); return
  }
  // Discard user-supplied proxy metadata. Preserve Host for upstream redirects.
  r.Header.Del("X-Forwarded-For")
  r.Header.Del("X-Forwarded-Host")
  r.Header.Del("X-Forwarded-Proto")
  r.Header.Del("Forwarded")
  proxy.ServeHTTP(w,r)
 })
}

func main() {
 u, err := url.Parse(os.Getenv("GATEWAY_URL"))
 if err != nil || u.Scheme != "http" || u.Host == "" { log.Fatal("Invalid GATEWAY_URL") }
 target := os.Getenv("DESKTOP_TARGET")
 if target == "" { log.Fatal("DESKTOP_TARGET required") }
 addr := os.Getenv("LISTEN_ADDR"); if addr == "" { addr = ":8080" }
 s := &http.Server{Addr:addr,Handler:handler(u,target),ReadHeaderTimeout:10*time.Second,IdleTimeout:90*time.Second,MaxHeaderBytes:32768}
 log.Fatal(s.ListenAndServe())
}
