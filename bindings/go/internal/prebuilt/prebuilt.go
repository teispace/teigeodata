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
	"aarch64-apple-darwin":       "5a241c9f1321ca94d9027c62112ca646a627da52aeeb3d183ee4e9fc0059075f",
	"aarch64-apple-ios":          "7d97bb4647480db47679d20198859bbc91413f4376978d0e8d80107accbfd2c0",
	"aarch64-apple-ios-sim":      "10b1ab441ca88fdd79083c1180a5c515061a8aa76e7d76996ccee1ef2b413e31",
	"aarch64-linux-android":      "f28e5751bc4cea9792a0bfc03a5dd4aa0f48a2a6ac30e243382decc35ee6d551",
	"aarch64-pc-windows-msvc":    "05405c6223f1a26a7d6affdc9b0988b5e11f8da88949b94c7db1cf3a7d9c4cae",
	"aarch64-unknown-linux-gnu":  "4643c2a226bb145979fd60929c560dff7a0e5e624f428bde07c35dc442d59f5a",
	"aarch64-unknown-linux-musl": "faeb78fdec4834496ebadc10f004a693e6341187983bf881daa3db813307db6a",
	"armv7-linux-androideabi":    "b765a436cd32600b244cf44a2e9c4c60f0b749b8d275fea465ef18b2f41bc614",
	"x86_64-apple-darwin":        "aad24a9ab443abd0029f5d2a49ce200974490dcc98fd103c3957086615527e91",
	"x86_64-apple-ios":           "bc34bd7c741857823ec70d62e8a12f99f0f085399c7b2127b43bb4224189f2ca",
	"x86_64-linux-android":       "fee622f5451da4dc18745371753d89f2dbb8ad012fb5c2e41214c33d27722ff6",
	"x86_64-pc-windows-msvc":     "6ef1900585925766d47c094021624011d340396d23ce4efc13a58d805cb1762c",
	"x86_64-unknown-linux-gnu":   "a34dcff24a0da6ad71be8682d1ff57f34a612db92b19decd967e80bcd5e7b257",
	"x86_64-unknown-linux-musl":  "f848cff526b4616421341e82ec78b55100830c48d9503ac27b540fcff5d5da82",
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
