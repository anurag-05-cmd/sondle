## Sondle for Windows 10 and 11 x64

**[Download the Windows installer](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.5/Sondle-Setup-x64.exe)** | [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.5/Sondle-Portable-x64.zip)

Close Sondle and run **Sondle-Setup-x64.exe** over your existing installation. Your local library and preferences stay in place. For a portable copy, extract the **entire ZIP**, including the **_internal** folder, into a new directory. Open **sondle.exe**. No separate Python or Rust installation is needed.

### Search and playback

Songs that are missing from the music catalogue can now appear from YouTube video search. Try a title and artist together. For example, search for **Wishes by Talwiinder**. Matching recordings rank above covers. A temporary connection refusal or 502–504 response before playback can retry once. Sign-in requirements, rate limits and access restrictions still apply.

### Lyrics

Open the wave icon and choose **Look up**. Sondle checks LRCLIB first, then YouTube captions for a matching video if needed. Paired lines, including the bilingual format used on **Despacito**, now start with one text. Switch with **Show English** or **Show alternate** and **Show original**. **Find English** looks for an English caption track on the same recording. Availability depends on the provider. Local LRC files work offline.

### Signed player updates

Upgrade manually once from Preview 4 or earlier. Future compatible player updates appear under **Settings → Software updates**. Select **Check for updates**, then **Download update** and **Restart and install**. Choose automatic checks, automatic downloads or manual checks, and switch between prereleases and stable releases. The player verifies an Ed25519 signature and SHA-256 before replacing itself. Runtime changes still require a complete package.

### Verification and limits

The installer does not carry a Windows Authenticode signature. Windows may show a publisher warning. Keep security protections enabled. SHA256SUMS covers both packages and both updater assets. The standalone sondle.exe is for the updater and requires the rest of the package. Cloud accounts remain disabled.

[Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49517833747) | [Player source](https://github.com/anurag-05-cmd/sondle/tree/4536fda9b8187d6f75697d31708a94a889fab3d690db38ef41f49860a2b282b6)

### Included tools and source

The installer includes the unmodified QuickJS-NG executable ([v0.18.0 source](https://github.com/quickjs-ng/quickjs/tree/v0.18.0), MIT) and the Windows executable of [yt-dlp 2026.12.12](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) (GPLv3+). Download the [yt-dlp source archive](https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.tar.gz), [build scripts](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12/.github/workflows) and [component licences and source locations](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/THIRD_PARTY_LICENSES.txt). The same notices accompany the binaries. [Report missing source](https://github.com/anurag-05-cmd/sondle/issues) to the distributor.
