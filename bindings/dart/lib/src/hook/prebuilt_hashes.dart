// The prebuilt libraries of this package's release (its pubspec version), by Rust target
// triple. Written by the release pipeline (`cargo xtask release-pin`) from the files it
// uploads; empty in a checkout between releases, where the hook builds from source.

/// SHA-256 of each target's library file, lowercase hex.
const prebuiltSha256 = <String, String>{
  'aarch64-apple-darwin': '5193566956bb2ccda5cd48666d5bd8d6150006f1425df2265ece94686ed060e9',
  'aarch64-apple-ios': '83976d5c7cd5972cdda75e8b725936458d2c976e004aaabba463e09b678abc89',
  'aarch64-apple-ios-sim': '94920f1e8693b495ce7babf8f62a9df18a405b93e4bc9322358fc2869ea62b7c',
  'aarch64-linux-android': 'd3a81d439b01032154d2fb7f93d73a354ed82b8f8aeccb419954e4dbc40f594c',
  'aarch64-pc-windows-msvc': '8c3a22860edca49827c41810ab4b6461996f1987a28f936ca58e515fa055ab94',
  'aarch64-unknown-linux-gnu': '5ba8cbc0b8072b56ac57e8176e0e3c16ac332ff8c5cd48c4e1b292fda936a875',
  'aarch64-unknown-linux-musl': '6df6a2cef804889614dac7608f0f5fe9a14e2025f51a2c0851b5748f5d54098b',
  'armv7-linux-androideabi': 'e9257303dd95a89ef50ffd123cca8de19247fa77ca849e6a1ee61dd48168cb88',
  'x86_64-apple-darwin': 'ee56744c7d9755e5d3a34f4552f31ec15addea4f6d3f0463d46c7c80950cd11b',
  'x86_64-apple-ios': '87da174c8771980c0cd91f4e86abbb6766cb2ee6db52d9eeef78785c7c65c750',
  'x86_64-linux-android': '7b9709b0e2946896b92833c3b2b966af19ae4c11012e1cb519cc617efdca1243',
  'x86_64-pc-windows-msvc': 'ba92753762ac3c12e89092a0b116d697663706889901756f5fd9010f8b5d519b',
  'x86_64-unknown-linux-gnu': '28abaca7242e5e962d4bd9c41f37e2925ad79d358b6295600109949c56b6b047',
  'x86_64-unknown-linux-musl': '46c431aa67f0c0d55c7f66289f888bc3fba0d8cf7c27bf34f274f5beef046c90',
};
