// Package prebuilt names the release's prebuilt libraries: the version this module calls, each
// platform's Rust triple and file, where a fetched library is cached, and its pinned SHA-256.
// The loader reads the cache; package fetch fills it.
package prebuilt

import (
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"os"
	"path/filepath"
	"runtime"
)

// Version is the library version this module's generated code calls. The loader refuses a
// library of another version.
const Version = "1.5.0"

// Base is where releases are downloaded from: Base + "/v" + Version + "/" + Asset(triple).
const Base = "https://github.com/teispace/teigeodata/releases/download"

// SHA256 is each triple's library file, lowercase hex. The release pipeline writes it when it
// uploads the libraries (phase 5.10); until the first such release it is empty, and a library
// comes from TEIGEODATA_LIB, LoadLibrary or the system's library path.
var SHA256 = map[string]string{
	"aarch64-apple-darwin":       "5193566956bb2ccda5cd48666d5bd8d6150006f1425df2265ece94686ed060e9",
	"aarch64-apple-ios":          "83976d5c7cd5972cdda75e8b725936458d2c976e004aaabba463e09b678abc89",
	"aarch64-apple-ios-sim":      "94920f1e8693b495ce7babf8f62a9df18a405b93e4bc9322358fc2869ea62b7c",
	"aarch64-linux-android":      "d3a81d439b01032154d2fb7f93d73a354ed82b8f8aeccb419954e4dbc40f594c",
	"aarch64-pc-windows-msvc":    "8c3a22860edca49827c41810ab4b6461996f1987a28f936ca58e515fa055ab94",
	"aarch64-unknown-linux-gnu":  "5ba8cbc0b8072b56ac57e8176e0e3c16ac332ff8c5cd48c4e1b292fda936a875",
	"aarch64-unknown-linux-musl": "6df6a2cef804889614dac7608f0f5fe9a14e2025f51a2c0851b5748f5d54098b",
	"armv7-linux-androideabi":    "e9257303dd95a89ef50ffd123cca8de19247fa77ca849e6a1ee61dd48168cb88",
	"x86_64-apple-darwin":        "ee56744c7d9755e5d3a34f4552f31ec15addea4f6d3f0463d46c7c80950cd11b",
	"x86_64-apple-ios":           "87da174c8771980c0cd91f4e86abbb6766cb2ee6db52d9eeef78785c7c65c750",
	"x86_64-linux-android":       "7b9709b0e2946896b92833c3b2b966af19ae4c11012e1cb519cc617efdca1243",
	"x86_64-pc-windows-msvc":     "ba92753762ac3c12e89092a0b116d697663706889901756f5fd9010f8b5d519b",
	"x86_64-unknown-linux-gnu":   "28abaca7242e5e962d4bd9c41f37e2925ad79d358b6295600109949c56b6b047",
	"x86_64-unknown-linux-musl":  "46c431aa67f0c0d55c7f66289f888bc3fba0d8cf7c27bf34f274f5beef046c90",
}

// Triple is this platform's Rust target triple.
func Triple() (string, error) {
	arch := map[string]string{"amd64": "x86_64", "arm64": "aarch64"}[runtime.GOARCH]
	if arch == "" {
		return "", errors.New("teigeodata: no library for " + runtime.GOOS + "/" + runtime.GOARCH)
	}
	switch runtime.GOOS {
	case "darwin":
		return arch + "-apple-darwin", nil
	case "linux":
		if musl() {
			return arch + "-unknown-linux-musl", nil
		}
		return arch + "-unknown-linux-gnu", nil
	case "windows":
		return arch + "-pc-windows-msvc", nil
	}
	return "", errors.New("teigeodata: no library for " + runtime.GOOS + "/" + runtime.GOARCH)
}

// musl reports whether this Linux runs musl: its dynamic loader is /lib/ld-musl-<arch>.so.1.
func musl() bool {
	found, _ := filepath.Glob("/lib/ld-musl-*.so.1")
	return len(found) > 0
}

// FileName is the library's file name on this platform.
func FileName() string {
	switch runtime.GOOS {
	case "windows":
		return "teigeodata.dll"
	case "darwin":
		return "libteigeodata.dylib"
	}
	return "libteigeodata.so"
}

// Asset is the release asset holding triple's library (the Dart hook's name, D-289).
func Asset(triple string) string { return "teigeodata-" + Version + "-" + triple + "-" + FileName() }

// CachePath is where a fetched library for triple is kept: the user's cache directory, then
// teigeodata/<version>/<triple>/<file>.
func CachePath(triple string) (string, error) {
	dir, err := os.UserCacheDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(dir, "teigeodata", Version, triple, FileName()), nil
}

// FileSHA256 is the SHA-256 of a file, lowercase hex.
func FileSHA256(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}
