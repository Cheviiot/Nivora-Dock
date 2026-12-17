package main

import (
	"net/http/httptest"
	"testing"
)

func TestDisabled(t *testing.T) {
	s := &service{file: t.TempDir() + "/enabled", status: status{State: "off"}}
	control := s.control("secret")
	for _, tc := range []struct {
		path, token string
		want        int
	}{
		{"/enable?name=x", "", 403},
		{"/status", "", 403},
		{"/enable?name=bad.name", "secret", 409},
		{"/status", "secret", 200},
		{"/disable", "secret", 200},
	} {
		rec := httptest.NewRecorder()
		req := httptest.NewRequest("POST", tc.path, nil)
		req.Header.Set("Authorization", tc.token)
		control.ServeHTTP(rec, req)
		if rec.Code != tc.want {
			t.Fatal(tc.path, rec.Code)
		}
	}
}
