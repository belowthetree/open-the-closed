# open-the-closed (npm wrapper)

Zero-dependency npm launcher for the `otc` Rust binary.

```bash
npm install -g open-the-closed
otc --version
otc install --target all --scope user
```

Environment variables:
- `OTC_BINARY_PATH`: override the `otc` binary path.
- `OTC_VERSION`: pin a specific GitHub Release tag (defaults to `v<package.version>`).
- `OTC_SKIP_DOWNLOAD=1`: skip postinstall binary download.

See full documentation at https://github.com/belowthetree/open-the-closed.
