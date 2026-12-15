## Sondle for Windows 10 and 11 x64

**[Download the Windows installer](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.4/Sondle-Setup-x64.exe)** | [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.4/Sondle-Portable-x64.zip)

Close Sondle and run **Sondle-Setup-x64.exe** over your existing installation. Your local library and preferences stay in place. For a portable copy, extract the **entire ZIP**, including the **_internal** folder, into a new directory. Open **sondle.exe**. No separate Python or Rust installation is needed.

### Playback

The app tries a compatible direct AAC stream first. If no format is available before any audio arrives, Sondle can use the full QuickJS resolver. Verification and access denials stop the queue. The next queued song can be prepared earlier after a slow start.

The Windows helper is now unpacked during installation. This uses about 18 MB more disk space and avoids unpacking it on each play. Actual startup time depends on the recording and connection.

### Lyrics

Open the wave icon and select **Look up**. Sondle requests a matching recording from LRCLIB. When the full list of singers yields no match, a YouTube song with a known album can be checked once under the lead singer. The title, album and duration checks still apply. For YouTube tracks without a match, the bundled yt-dlp checks for timed captions on the same video. Automatic captions are labelled and can be inaccurate. Some songs have neither source. Local .lrc files still work offline.

### Verification and limits

The installer and portable tests use controlled AAC streams with delayed startup, format fallback, queue transitions and verification refusal. They also test metadata extraction using the packaged yt-dlp. Live availability varies by provider. Use only recordings you have permission to play.

This preview is unsigned. Keep Windows security protections enabled. SHA256SUMS is available for download integrity. Cloud accounts and automatic updates remain disabled.

[Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49508207958) | [Player source](https://github.com/anurag-05-cmd/sondle/tree/8a15c90562549a83429361f251d571b766b3e874bebe924e9e9dfcf3ac57e0f4)

### Included tools and source

The installer includes the unmodified QuickJS-NG executable ([v0.18.0 source](https://github.com/quickjs-ng/quickjs/tree/v0.18.0), MIT) and the Windows executable of [yt-dlp 2026.12.12](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) (GPLv3+). Download the [yt-dlp source archive](https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.tar.gz), [build scripts](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12/.github/workflows) and [component licences and source locations](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/THIRD_PARTY_LICENSES.txt). The same notices accompany the binaries. [Report missing source](https://github.com/anurag-05-cmd/sondle/issues) to the distributor.
