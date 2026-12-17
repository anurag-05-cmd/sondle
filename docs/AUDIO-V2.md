# Sondle Audio Engine V2 Experimental

Based on main at `50aba5f5f751144caf7c8a246965febde3db5158ed2eab194f62e24172e2143c` (0.2.4).
The portable application uses %LOCALAPPDATA%\SondleAudioV2 and a separate
Windows Credential Manager namespace. Updates are manual via experimental
prereleases only. To import an existing stable library and settings on first
launch, set SONDLE_V2_IMPORT=1 in that process environment. The source file
is opened read-only. Download ownership, cloud associations, update state and
credentials are excluded. Reconnect services explicitly. Remote account changes
after reconnecting affect the same account.
