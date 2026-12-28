# Beta Release Checklist — SAMVIO v0.1

## 1. Automated gates (CI must be green)

- [ ] `frontend` job — tsc + vitest pass on ubuntu-latest
- [ ] `rust` job — cargo test + clippy pass on windows-latest and ubuntu-22.04
- [ ] `macos` job — cargo test, clippy and the Tauri build check pass on macos-latest
- [ ] `tauri-build-check` — build compiles without errors on Windows and Linux
- [ ] `db_integration` — all 16 integration tests pass (includes 60-min soak)

---

## 2. Manual soak tests

Run on each target machine before releasing.

### 60-minute recording test

| Machine | Arch | Result | Dropped segments | Peak RAM | Notes |
|---------|------|--------|-----------------|----------|-------|
| MacBook Pro M-series | aarch64 | ☐ pass / ☐ fail | | | |
| MacBook Pro Intel | x86_64 | ☐ pass / ☐ fail | | | |
| Windows 11 | x86_64 | ☐ pass / ☐ fail | | | |

**Pass criteria:**
- Recording runs for 60 min without crash
- All `audio_segments` rows have `status = 'complete'`
- `transcript_segments` count matches expected (± 5%)
- Peak RSS < 800 MB
- Disk usage ≤ 250 MB for the session (2 sources × ~115 MB/hr)

### Kill -9 recovery test

1. Start a recording session
2. Let it run for at least 90 seconds (≥ 3 WAV segments written per source)
3. Force-quit the app: `kill -9 <pid>` on macOS/Linux or Task Manager on Windows
4. Reopen the app
5. Verify the recovery banner appears
6. Click "Finalise" and confirm the transcript is populated from on-disk segments

| Machine | Pre-kill segments | Post-restart segments | Recovery banner | ☐ pass / ☐ fail |
|---------|------------------|-----------------------|-----------------|-----------------|
| macOS M | | | | |
| macOS Intel | | | | |
| Windows 11 | | | | |

---

## 3. Permission matrix

### macOS (minimum 12.3)

| Permission | Dialog triggered | Granted | Denied (graceful) |
|-----------|-----------------|---------|-------------------|
| Microphone | ☐ | ☐ | ☐ |
| Screen & System Audio | ☐ | ☐ | ☐ |
| Accessibility (not required) | n/a | n/a | n/a |

### Windows 11

| Permission | Dialog triggered | Granted | Denied (graceful) |
|-----------|-----------------|---------|-------------------|
| Microphone (privacy settings) | ☐ | ☐ | ☐ |
| WASAPI loopback (no dialog) | n/a | ☐ | ☐ |

---

## 4. Install / uninstall matrix

### macOS `.dmg`

- [ ] DMG mounts cleanly
- [ ] App can be dragged to `/Applications`
- [ ] Gatekeeper: app opens without "unknown developer" warning (requires notarisation)
- [ ] First-launch: permission dialogs appear in correct order
- [ ] App data dir created at `~/Library/Application Support/com.samvio.app/`
- [ ] Uninstall: drag app to Trash, verify no orphan processes
- [ ] After uninstall: app data dir still present (user data preserved — intentional)

### Windows `.msi`

- [ ] Installer runs without UAC elevation error
- [ ] Shortcut created in Start Menu and Desktop
- [ ] App data dir created at `%APPDATA%\com.samvio.app\`
- [ ] Uninstall via Add/Remove Programs removes all app files
- [ ] After uninstall: app data dir still present (user data preserved — intentional)

---

## 5. Feature smoke test

Run before each release candidate on macOS and Windows.

| Feature | macOS | Windows |
|---------|-------|---------|
| Microphone capture + live transcript | ☐ | ☐ |
| System audio capture | ☐ | ☐ |
| Pause / resume | ☐ | ☐ |
| Stop → final-pass job queued | ☐ | ☐ |
| History: session list loads | ☐ | ☐ |
| History: transcript tab shows segments | ☐ | ☐ |
| History: rename session | ☐ | ☐ |
| History: FTS search returns results | ☐ | ☐ |
| History: Export TXT downloads file | ☐ | ☐ |
| History: Export Markdown downloads file | ☐ | ☐ |
| Notes: generate (local Ollama) | ☐ | ☐ |
| Notes: summary / decisions / actions displayed | ☐ | ☐ |
| Settings: API key saved to OS keychain | ☐ | ☐ |
| Settings: storage gauge shows non-zero bytes | ☐ | ☐ |
| Settings: device list refreshes | ☐ | ☐ |
| Delete session removes from list | ☐ | ☐ |

---

## 6. Signing checklist

### macOS

- [ ] `APPLE_CERTIFICATE` secret set in GitHub repo settings (base64 `.p12`)
- [ ] `APPLE_CERTIFICATE_PASSWORD` secret set
- [ ] `APPLE_SIGNING_IDENTITY` secret set (`Developer ID Application: Name (TEAMID)`)
- [ ] `APPLE_ID` secret set (Apple ID email)
- [ ] `APPLE_PASSWORD` secret set (app-specific password from appleid.apple.com)
- [ ] `APPLE_TEAM_ID` secret set
- [ ] `KEYCHAIN_PASSWORD` secret set (any strong random string)
- [ ] `spctl --assess --verbose /Applications/Meeting\ Recorder.app` → `accepted`
- [ ] `codesign -dv --verbose=4 /Applications/Meeting\ Recorder.app` → no errors

### Windows

- [ ] `TAURI_SIGNING_PRIVATE_KEY` secret set (for updater, not code signing)
- [ ] `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secret set
- [ ] (Optional beta) EV certificate imported in workflow
- [ ] SmartScreen warning does not appear after first run

---

## 7. Release steps

1. Merge `feature/release-plan` → `master`
2. Run full smoke test on master
3. Tag: `git tag v0.1.0 && git push --tags`
4. Watch `release.yml` workflow — builds dmg (arm64 + x86_64) and msi
5. Review draft GitHub Release — verify all 3 artifacts attached
6. Add release notes to the draft body
7. Run install/uninstall matrix on release artifacts (not dev builds)
8. Publish the draft release
