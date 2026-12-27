# Battat 
[🇷🇺 Русский](README-RU.md)

GUI client for Xray-core, inspired by NekoRay, Happ, Incy.
Doesn't provide any VPN servers or connection settings by itself.

[![matrix](https://img.shields.io/matrix/battat%3Amatrix.org?logo=matrix)](https://matrix.to/#/#battat:matrix.org)

## Platforms
- [x] Linux
- [x] Windows
- [ ] macOS
- [ ] Android

## Features
- [x] JSON import
- [x] Servers storage encryption
- [x] Custom Xray-core executable path in config
- [x] Custom routing settings in config
- [x] URL import
  - [x] VLESS URL import
  - [x] ShadowSocks URL import
  - [x] Hysteria2 URL import
- [ ] System Proxy
- [ ] TUN
- [ ] Display traffic and speed
- [ ] Subscriptions
  - [ ] Announcement
  - [ ] Auto-refresh
  - [ ] Support URL
  - [ ] Traffic limit (visual only)
  - [ ] Expire date (visual only)
  - [ ] Country flag or custom icon

## Why not Happ?
Happ is making good work and it's still one of the best GUI clients.
But it still has some downsides that I really don't like:

- **Closed source code**: 
  In my opinion, projects like these should be completely open-sourced on client side.
- **Encrypted links**:
  This feature is presented like it's safe to use, but it requires using centralized closed-source API and decrypting key is just bundled into application.
- **Telemetry can't be disabled completely**: It's just weird when "privacy-focused" application just constantly leaks some of your data and you can't even disable it.
- **Hiding some of features behind a paywall for VPN providers**: I'm just a big fan of free software and I don't like when an application asks money while running on my device using my servers.
- **Technical flaws**: It has many bugs that I also can't just fix on my own since it closed-source.

Most of these downsides is just breaking "my device - my rules" philosophy and giving application or VPN providers too much control on client side, more than to user themselves. And sometimes it just leaks your data without even leaving a possibility to turn it off.

Battat is created to address these problems, while trying to be backwards-compatible with Happ's formats: URL formats, subscription formats, HTTP headers, etc.

Yet Battat is still in early development and lacks many must-have features, so if you are using Happ and you are good with it, then I wouldn't recommend switching to Battat yet.

## Code of Conduct
This project adopts [Rust's code of conduct](https://rust-lang.org/policies/code-of-conduct/).

## Contributing
If you think you can make this project better, feel free to contribute!
`CONTRIBUTING.md` coming soon hopefully.

### AI Policy
You can submit AI-generated code, but you should check it if you can. If you can't check it because of a lack of knowledge in Rust, you can still submit it and someone can review it and maybe fix before merging.
AI-generated Issues is not very welcome here, but you can freely use AI to translate "handwritten" text from your language.

## License
This project is licensed under either of:

- MIT license ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

atCode of Conduct your option.

### Third-party

#### Xray-core
This project includes `.proto` files from Xray-core repository to generate gRPC API wrappers via `tonic-prost-build` in `battat_xray` crate. It's licensed under MPL-2.0 instead of general license of this project.

- Original repository: https://github.com/XTLS/Xray-core
- License: [Mozilla Public License 2.0 (MPL-2.0)](proto/xray/LICENSE)

Modified files, if any, are distributed under MPL-2.0.

#### Happ
This project is designed to be backward-compatible with Happ's most useful features and takes inspiration from it, but doesn't include any files owned by Happ.

#### INCY
This project uses INCY's [share link specification](https://github.com/INCY-DEV/incy-docs/blob/main/ru/dev-docs/share-links.md), but doesn't include any files owned by INCY.
