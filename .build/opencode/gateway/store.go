package main

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/rand"
	"crypto/sha256"
	"fmt"
	"log"
	"os"
	"path/filepath"
	"strings"

	"tailscale.com/ipn"
)

// Separate key domain from the existing server password. Bind ciphertext
// to the requested Tailscale state ID, and never put that ID in a path.
type nodeStore struct {
	dir string
	key cipher.AEAD
}

func (n *nodeStore) path(id ipn.StateKey) string {
	return filepath.Join(n.dir, fmt.Sprintf("%x.enc", sha256.Sum256([]byte(id))))
}

func (n *nodeStore) ReadState(id ipn.StateKey) ([]byte, error) {
	data, err := os.ReadFile(n.path(id))
	if os.IsNotExist(err) {
		return nil, ipn.ErrStateNotExist
	}
	if err != nil {
		return nil, err
	}
	size := n.key.NonceSize()
	if len(data) < size {
		return nil, fmt.Errorf("invalid node state")
	}
	return n.key.Open(nil, data[:size], data[size:], []byte(id))
}

func (n *nodeStore) WriteState(id ipn.StateKey, data []byte) error {
	if data == nil {
		err := os.Remove(n.path(id))
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	nonce := make([]byte, n.key.NonceSize())
	if _, err := rand.Read(nonce); err != nil {
		return err
	}
	f, err := os.CreateTemp(n.dir, ".state-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	defer f.Close()
	if _, err := f.Write(n.key.Seal(nonce, nonce, data, []byte(id))); err != nil {
		return err
	}
	if err := f.Sync(); err != nil {
		return err
	}
	return os.Rename(f.Name(), n.path(id))
}

func (s *service) init(dir, secret string) {
	dir = filepath.Join(dir, "tailnet")
	if err := os.MkdirAll(dir, 0700); err != nil {
		log.Fatal(err)
	}
	key := sha256.Sum256([]byte("opencode-tailnet-v1:" + secret))
	block, _ := aes.NewCipher(key[:])
	aead, _ := cipher.NewGCM(block)
	s.store = &nodeStore{dir, aead}
	s.file = filepath.Join(dir, "enabled")
}

func (s *service) resume() {
	data, err := os.ReadFile(s.file)
	if err == nil {
		if _, err := s.command("enable", strings.TrimSpace(string(data))); err != nil {
			s.set(status{State: "error"})
		}
	}
}
