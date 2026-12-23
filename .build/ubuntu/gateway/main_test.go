package main
import("encoding/json";"fmt";"net/http";"net/http/httptest";"net/url";"strings";"testing")
func TestBroker(t *testing.T){
 calls:=0
 upstream:=httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){
  calls++
  switch r.URL.Path{
  case "/jet/webapp/app-token":
   u,p,ok:=r.BasicAuth();if !ok||u!="desktop"||p!="password"{t.Error("wrong gateway auth")}
  case "/jet/webapp/session-token":
   var req tokenRequest;json.NewDecoder(r.Body).Decode(&req)
   if req.Destination!="tcp://desktop:3389"||req.Protocol!="rdp"||req.Lifetime!=60||req.SessionID==""||r.Header.Get("Authorization")!="Bearer a.b.c"{t.Errorf("bad scope: %#v",req)}
  default:t.Error("unexpected upstream path")
  };fmt.Fprint(w,"a.b.c")
 }));defer upstream.Close()
 u,_:=url.Parse(upstream.URL);h:=handler(u,"desktop:3389","password",http.Dir(t.TempDir()))
 for _,x:=range []struct{method,path,origin,body string;code int}{
  {"POST","/api/session","http://example.com","{}",200},
  {"POST","/api/session","http://other.com","{}",403},
  {"POST","/api/session","","{}",403},
  {"POST","/api/session","http://example.com",`{"destination":"other"}`,400},
  {"POST","/jet/webapp/session-token","http://example.com","{}",404},
  {"POST","/jet/webapp/app-token","http://example.com","{}",404},
  {"GET","/jet/net/scan","http://example.com","",404},
  {"GET","/jet/rdp","http://example.com","",403},
 }{
  w:=httptest.NewRecorder();r:=httptest.NewRequest(x.method,"http://example.com"+x.path,strings.NewReader(x.body));r.Header.Set("Origin",x.origin);r.Header.Set("X-Desktop-Request","1");h.ServeHTTP(w,r)
  if w.Code!=x.code{t.Errorf("%s %s got %d want %d",x.method,x.path,w.Code,x.code)}
  if x.code==200{if !strings.Contains(w.Body.String(),`"destination":"desktop:3389"`)||w.Header().Get("Cache-Control")!="no-store"{t.Error("bad response")}}
 }
 if calls!=2{t.Errorf("unexpected upstream calls %d",calls)}
}
