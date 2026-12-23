package main
import("net/http";"net/http/httptest";"net/url";"strings";"testing";"io")
func TestRoutes(t *testing.T){
 upstream:=httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){
  b,_:=io.ReadAll(r.Body); if r.URL.Path=="/jet/webapp/session-token" && !strings.Contains(string(b),`"destination":"tcp://desktop:3389"`){t.Errorf("wrong target: %s",b)}
  w.WriteHeader(204)
 })); defer upstream.Close()
 u,_:=url.Parse(upstream.URL); h:=handler(u,"desktop:3389")
 for _,x:=range []struct{method,path,body string;code int}{
  {"GET","/jet/webapp/client/login","",204},
  {"POST","/jet/webapp/app-token","{}",204},
  {"POST","/jet/webapp/session-token",`{"content_type":"ASSOCIATION","protocol":"rdp","destination":"desktop:3389","session_id":"test","lifetime":60}`,204},
  {"POST","/jet/webapp/session-token",`{"content_type":"ASSOCIATION","protocol":"rdp","destination":"192.168.1.1:3389","session_id":"test","lifetime":60}`,403},
  {"POST","/jet/webapp/session-token",`{"content_type":"NETSCAN","lifetime":60}`,403},
  {"POST","/jet/webapp/session-token",`{"content_type":"JMUX","protocol":"rdp","destination":"desktop:3389","session_id":"test","lifetime":60}`,403},
  {"GET","/jet/net/scan","",404},
  {"GET","/jet/rdp","",400},
  {"GET","/jet/webapp/client/../session-token","",400},
  {"GET","/jet/webapp/client/%2e%2e/session-token","",400},
 }{
  w:=httptest.NewRecorder(); h.ServeHTTP(w,httptest.NewRequest(x.method,x.path,strings.NewReader(x.body))); if w.Code!=x.code {t.Errorf("%s %s got %d want %d",x.method,x.path,w.Code,x.code)}
 }
}
