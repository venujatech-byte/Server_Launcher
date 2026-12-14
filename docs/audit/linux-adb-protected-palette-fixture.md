# F-922: Test-only Linux DroidM palette admission

The parent already passes its resolved theme and display colors to the
cockpit. This presentation-only input is neither an authentication proof
nor permission to open a profile. A supplied theme bypasses storage and
uses the same palette values regardless of the parent's profile lease.

The protected-palette policy is exercised only in Linux test code. It
proves that a cockpit without the supplied theme can read existing legacy
preferences under a held inactive admission, or use the built-in palette
for protected, busy, or ambiguous selected roots. Its first-use path never
opens a newly appearing canonical settings file. The fallback extraction
keeps the existing CWD, parent, HOME and executable order without parsing
any different schema or treating invalid files as absent.

The ordinary Tauri command continues to call the original
`ConfigFile::load_from_file(&ConfigFile::default_path())` loader on Linux
and Windows. It does not select the protected policy, including when the
selected config path is busy, aliased, or missing. Protected startup still
needs an explicit policy selector before activation. SSH askpass and both
remote viewer modes need their own credential/profile handoff. No ADB
device or Tauri process is used by these fixtures.
