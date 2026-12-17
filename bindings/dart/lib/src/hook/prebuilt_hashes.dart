// The prebuilt libraries of this package's release (its pubspec version), by Rust target
// triple. Written by the release pipeline (`cargo xtask release-pin`) from the files it
// uploads; empty in a checkout between releases, where the hook builds from source.

/// SHA-256 of each target's library file, lowercase hex.
const prebuiltSha256 = <String, String>{
  'aarch64-apple-darwin': '5a241c9f1321ca94d9027c62112ca646a627da52aeeb3d183ee4e9fc0059075f',
  'aarch64-apple-ios': '7d97bb4647480db47679d20198859bbc91413f4376978d0e8d80107accbfd2c0',
  'aarch64-apple-ios-sim': '10b1ab441ca88fdd79083c1180a5c515061a8aa76e7d76996ccee1ef2b413e31',
  'aarch64-linux-android': 'f28e5751bc4cea9792a0bfc03a5dd4aa0f48a2a6ac30e243382decc35ee6d551',
  'aarch64-pc-windows-msvc': '05405c6223f1a26a7d6affdc9b0988b5e11f8da88949b94c7db1cf3a7d9c4cae',
  'aarch64-unknown-linux-gnu': '4643c2a226bb145979fd60929c560dff7a0e5e624f428bde07c35dc442d59f5a',
  'aarch64-unknown-linux-musl': 'faeb78fdec4834496ebadc10f004a693e6341187983bf881daa3db813307db6a',
  'armv7-linux-androideabi': 'b765a436cd32600b244cf44a2e9c4c60f0b749b8d275fea465ef18b2f41bc614',
  'x86_64-apple-darwin': 'aad24a9ab443abd0029f5d2a49ce200974490dcc98fd103c3957086615527e91',
  'x86_64-apple-ios': 'bc34bd7c741857823ec70d62e8a12f99f0f085399c7b2127b43bb4224189f2ca',
  'x86_64-linux-android': 'fee622f5451da4dc18745371753d89f2dbb8ad012fb5c2e41214c33d27722ff6',
  'x86_64-pc-windows-msvc': '6ef1900585925766d47c094021624011d340396d23ce4efc13a58d805cb1762c',
  'x86_64-unknown-linux-gnu': 'a34dcff24a0da6ad71be8682d1ff57f34a612db92b19decd967e80bcd5e7b257',
  'x86_64-unknown-linux-musl': 'f848cff526b4616421341e82ec78b55100830c48d9503ac27b540fcff5d5da82',
};
