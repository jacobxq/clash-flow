<h1 align="center">
  <img src="./src-tauri/icons/icon.png" alt="Clash-Flow" width="128" />
  <br>
  Clash-Flow
</h1>

<h3 align="center">
  A cross-platform proxy client based on <a href="https://github.com/tauri-apps/tauri">Tauri</a> and <a href="https://github.com/MetaCubeX/mihomo">mihomo</a>, for Windows, macOS, Linux and Android.
</h3>

## Install

Download the installer for your platform from the [Release page](https://github.com/jacobxq/clash-flow/releases).
Supports Windows (x64/arm64), Linux (x64/arm64) and macOS 11+ (Intel/Apple Silicon). Android APKs are built from source (see Development).

## Features

- Built on Rust and the Tauri 2 framework
- Bundled [mihomo](https://github.com/MetaCubeX/mihomo) core, with the `Alpha` core available as an alternative
- Profile management with Merge and Script extensions, and configuration syntax hints
- System proxy with guard, and `TUN` (virtual network interface) mode
- Visual proxy and rule editing
- WebDAV backup and sync
- Per-app proxy on macOS: route selected apps through their own outbound while everything else goes direct
- Android client with an embedded mihomo core and `VpnService`-based TUN

## Development

See [CONTRIBUTING.md](./CONTRIBUTING.md) for more details.

To run the development server, execute the following commands after all prerequisites for **Tauri** are installed:

```shell
pnpm i
pnpm run prebuild
pnpm dev
```

`pnpm dev` runs the desktop app in debug mode against the single Service
channel: an installed service is reused, and an uninstalled one keeps the app
in Sidecar mode. Debug sessions keep their profiles and settings in the
isolated `.dev` application data directory.

To build the Android APK, run `pnpm build:android` (requires the Android SDK/NDK and Go).

## Contributions

Issue and PR welcome!

## Acknowledgement

Clash-Flow is derived from [clash-verge-rev/clash-verge-rev](https://github.com/clash-verge-rev/clash-verge-rev) and keeps its GPL-3.0 license. It was based on or inspired by these projects and so on:

- [clash-verge-rev/clash-verge-rev](https://github.com/clash-verge-rev/clash-verge-rev): A Clash Meta GUI based on Tauri, continuation of Clash Verge.
- [zzzgydi/clash-verge](https://github.com/zzzgydi/clash-verge): A Clash GUI based on tauri. Supports Windows, macOS and Linux.
- [tauri-apps/tauri](https://github.com/tauri-apps/tauri): Build smaller, faster, and more secure desktop applications with a web frontend.
- [Dreamacro/clash](https://github.com/Dreamacro/clash): A rule-based tunnel in Go.
- [MetaCubeX/mihomo](https://github.com/MetaCubeX/mihomo): A rule-based tunnel in Go.
- [Fndroid/clash_for_windows_pkg](https://github.com/Fndroid/clash_for_windows_pkg): A Windows/macOS GUI based on Clash.
- [vitejs/vite](https://github.com/vitejs/vite): Next generation frontend tooling. It's fast!

## Privacy

Clash-Flow does not collect any user data; configuration and logs stay on
your own device. See the [Privacy Policy](./PRIVACY.md) for details.

## License

GPL-3.0 License. See [License here](./LICENSE) for details.
