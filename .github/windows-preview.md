## Sondle for Windows 10 and 11 x64

**[Download the Windows installer](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.2/Sondle-Setup-x64.exe)** · [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.2/Sondle-Portable-x64.zip)

Close Sondle and run **Sondle-Setup-x64.exe** over your existing installation. Your local library and preferences stay in place. For a portable copy, extract the entire ZIP to a new folder and open **sondle.exe**. Both editions use the same local library. No separate Rust or Python installation is required.

### Search and playlist playback

- Sondle allows up to 60 seconds for the first audio bytes to arrive. The 20-second stall timeout still applies after streaming starts.
- Both editions include yt-dlp 2026.12.12 and use the adjacent helper by default. The player can select compatible AAC-LC tracks when the provider offers a different format ID.
- Provider errors such as a network failure or verification request stop playback on the affected song so you can retry without losing your place in the queue.

### Verification and limits

In a [Preview 1 comparison](https://github.com/anurag-05-cmd/sondle/actions/runs/49497159483), delaying the first audio by 21 seconds caused the first track to be skipped. The [Preview 2 queue check](https://github.com/anurag-05-cmd/sondle/actions/runs/49497472434/job/152379069363) decoded both tracks under the same delay.

The package tests exercise a delayed start, two-track AAC decoding and a simulated verification refusal in both editions. They use a controlled audio source. Live availability depends on the provider and network. Use only recordings you have permission to play.

This preview is unsigned. Keep Windows security protections enabled. SHA256SUMS is available for download integrity. Cloud accounts and automatic updates remain disabled.

[Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49496767069) · [Player source](https://github.com/anurag-05-cmd/sondle/tree/81b96c77a3a28eba048262f83afb539c61953f1dea13c7e43998f97636dc0c61)

### Included tools and source

The installer includes the unmodified QuickJS-NG executable ([v0.18.0 source](https://github.com/quickjs-ng/quickjs/tree/v0.18.0), MIT) and the Windows executable of [yt-dlp 2026.12.12](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) (GPLv3+). Download the [yt-dlp source archive](https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.tar.gz), [build scripts](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12/.github/workflows) and [component licences and source locations](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/THIRD_PARTY_LICENSES.txt). The same notices accompany the binaries. [Report missing source](https://github.com/anurag-05-cmd/sondle/issues) to the distributor.
