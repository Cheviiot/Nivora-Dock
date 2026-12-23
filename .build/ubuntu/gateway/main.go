// Single-desktop session broker. The front service is only reachable via the
// authenticated Umbrel app proxy or the app's isolated private networks.
package main

import (
 "bytes"
 "context"
 "crypto/rand"
 "encoding/json"
 "fmt"
 "io"
 "log"
 "net/http"
 "net/http/httputil"
 "net/url"
 "os"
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

func mint(ctx context.Context, client *http.Client, upstream *url.URL, route string, payload any, authorization func(*http.Request)) (string,error) {
 body, err:=json.Marshal(payload); if err!=nil{return "",err}
 req,err:=http.NewRequestWithContext(ctx,http.MethodPost,upstream.ResolveReference(&url.URL{Path:route}).String(),bytes.NewReader(body));if err!=nil{return "",err}
 req.Header.Set("Content-Type","application/json")
 authorization(req)
 res,err:=client.Do(req);if err!=nil{return "",err};defer res.Body.Close()
 if res.StatusCode!=200{return "",fmt.Errorf("upstream status %d",res.StatusCode)}
 raw,err:=io.ReadAll(io.LimitReader(res.Body,16385));if err!=nil||len(raw)>16384{return "",fmt.Errorf("invalid token response")}
 token:=strings.TrimSpace(string(raw))
 if strings.HasPrefix(token,"\""){if json.Unmarshal(raw,&token)!=nil{return "",fmt.Errorf("invalid token")}}
 if len(strings.Split(token,"."))!=3{return "",fmt.Errorf("invalid token")}
 return token,nil
}

func sessionID()(string,error){
 var b [16]byte
 if _,err:=rand.Read(b[:]);err!=nil{return "",err}
 b[6]=(b[6]&0x0f)|0x40;b[8]=(b[8]&0x3f)|0x80
 return fmt.Sprintf("%x-%x-%x-%x-%x",b[0:4],b[4:6],b[6:8],b[8:10],b[10:16]),nil
}

// Restrict browser API requests to this origin. Authentication is enforced by
// Umbrel app_proxy; the front has no published port and no default network.
func sameOrigin(r *http.Request) bool {
 site:=r.Header.Get("Sec-Fetch-Site")
 if site!=""&&site!="same-origin"{return false}
 origin,err:=url.Parse(r.Header.Get("Origin"))
 if err!=nil||origin.Host==""||(origin.Scheme!="http"&&origin.Scheme!="https")||origin.Path!=""||origin.RawQuery!=""||origin.User!=nil{return false}
 return strings.EqualFold(origin.Host,r.Host)
}

func handler(upstream *url.URL, desktop,password string, assets http.FileSystem) http.Handler {
 proxy:=httputil.NewSingleHostReverseProxy(upstream)
 client:=&http.Client{Timeout:12*time.Second,CheckRedirect:func(*http.Request,[]*http.Request)error{return http.ErrUseLastResponse}}
 files:=http.FileServer(assets)
 // Only a modest number of concurrent token negotiations are necessary.
 slots:=make(chan struct{},4)
 return http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){
  w.Header().Set("X-Content-Type-Options","nosniff")
  w.Header().Set("Referrer-Policy","no-referrer")
  w.Header().Set("Cache-Control","no-store")
  if r.URL.RawPath!="" {http.Error(w,"Invalid path",400);return}
  switch r.URL.Path{
  case "/api/session":
   if r.Method!=http.MethodPost||r.Header.Get("X-Desktop-Request")!="1"||!sameOrigin(r){http.Error(w,"Forbidden",403);return}
   var empty map[string]any
   d:=json.NewDecoder(http.MaxBytesReader(w,r.Body,64))
   if d.Decode(&empty)!=nil||empty==nil||len(empty)!=0||d.Decode(new(any))!=io.EOF{http.Error(w,"Invalid request",400);return}
   select{case slots<-struct{}{}:defer func(){<-slots}();default:http.Error(w,"Busy",429);return}
   app,err:=mint(r.Context(),client,upstream,"/jet/webapp/app-token",map[string]any{"content_type":"WEBAPP","subject":"desktop","lifetime":60},func(req *http.Request){req.SetBasicAuth("desktop",password)})
   if err!=nil{log.Printf("Gateway login: %v",err);http.Error(w,"Desktop starting",503);return}
   id,err:=sessionID();if err!=nil{http.Error(w,"Session unavailable",503);return}
   token,err:=mint(r.Context(),client,upstream,"/jet/webapp/session-token",tokenRequest{"ASSOCIATION","rdp","tcp://"+desktop,id,60},func(req *http.Request){req.Header.Set("Authorization","Bearer "+app)})
   if err!=nil{log.Printf("Gateway session: %v",err);http.Error(w,"Desktop starting",503);return}
   w.Header().Set("Content-Type","application/json")
   // RDP NLA requires credentials in the browser's WASM runtime. They are
   // delivered only through the authenticated private app proxy, never stored.
   json.NewEncoder(w).Encode(map[string]string{"token":token,"username":"desktop","password":password,"destination":desktop})
  case "/jet/rdp":
   if r.Method!=http.MethodGet||!strings.EqualFold(r.Header.Get("Upgrade"),"websocket")||!sameOrigin(r){http.Error(w,"Forbidden",403);return}
   r.Header.Del("X-Forwarded-For");r.Header.Del("X-Forwarded-Host");r.Header.Del("X-Forwarded-Proto");r.Header.Del("Forwarded")
   proxy.ServeHTTP(w,r)
  case "/", "/index.html","/desktop.css","/desktop.js","/icon.svg","/vendor/iron-remote-desktop.js","/vendor/iron-remote-desktop-rdp.js":
   if r.Method!=http.MethodGet&&r.Method!=http.MethodHead{http.Error(w,"Method not allowed",405);return}
   w.Header().Set("Content-Security-Policy","default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' ws: wss: data:; worker-src 'self' blob:; base-uri 'none'; object-src 'none'; frame-ancestors 'self'")
   files.ServeHTTP(w,r)
  default:http.NotFound(w,r)
  }
 })
}

func main(){
 u,err:=url.Parse(os.Getenv("GATEWAY_URL"));if err!=nil||u.Scheme!="http"||u.Host==""{log.Fatal("Invalid GATEWAY_URL")}
 target,password:=os.Getenv("DESKTOP_TARGET"),os.Getenv("RDP_PASSWORD")
 if target==""||password==""{log.Fatal("DESKTOP_TARGET and RDP_PASSWORD required")}
 addr:=os.Getenv("LISTEN_ADDR");if addr==""{addr=":8080"}
 assets:=os.Getenv("WEB_ROOT");if assets==""{assets="/usr/local/share/ubuntu-web"}
 s:=&http.Server{Addr:addr,Handler:handler(u,target,password,http.Dir(assets)),ReadHeaderTimeout:10*time.Second,IdleTimeout:90*time.Second,MaxHeaderBytes:32768}
 log.Fatal(s.ListenAndServe())
}
