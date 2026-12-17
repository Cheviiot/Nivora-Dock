package main

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
)

const basic = "# Global instructions\nFollow the existing project conventions and locked versions.\nRun relevant checks and report what passed and what remains unverified.\nDo not expose secrets or publish changes without permission.\n"

type preferences struct {
	path   string
	legacy string
	marker string
}

func (p preferences) status() (string, error) {
	info, err := os.Lstat(p.path)
	if errors.Is(err, os.ErrNotExist) {
		return "none", nil
	}
	if err != nil {
		return "", err
	}
	if !info.Mode().IsRegular() || info.Size() != int64(len(p.legacy)) {
		return "keep", nil
	}
	data, err := os.ReadFile(p.path)
	if err != nil {
		return "", err
	}
	if string(data) == p.legacy {
		return "legacy", nil
	}
	return "keep", nil
}

func (p preferences) needsChoice() (bool, error) {
	_, err := os.Stat(p.marker)
	if err == nil {
		return false, nil
	}
	if !errors.Is(err, os.ErrNotExist) {
		return false, err
	}
	mode, err := p.status()
	return mode == "legacy", err
}

var invalidRules = errors.New("invalid instructions")
var changedRules = errors.New("instructions changed")

func (p preferences) apply(mode, custom string) error {
	current, err := p.status()
	if err != nil {
		return err
	}
	if current == "keep" && mode != "keep" {
		return changedRules
	}
	var text string
	switch mode {
	case "keep":
		if current != "keep" {
			return changedRules
		}
		return nil
	case "none":
		if current == "legacy" {
			return os.Remove(p.path)
		}
		return nil
	case "legacy":
		text = p.legacy
	case "basic":
		text = basic
	case "custom":
		if strings.TrimSpace(custom) == "" || len(custom) > 32768 || strings.ContainsRune(custom, 0) {
			return invalidRules
		}
		text = custom
	default:
		return invalidRules
	}
	tmp, err := os.CreateTemp(filepath.Dir(p.path), ".rules-*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	defer tmp.Close()
	if _, err := tmp.WriteString(text); err != nil {
		return err
	}
	if err := tmp.Sync(); err != nil {
		return err
	}
	if current == "none" {
		return os.Link(tmp.Name(), p.path)
	}
	return os.Rename(tmp.Name(), p.path)
}
