# Independent, opt-in endpoint control. Does not change Sondle's Reqwest build.
$ErrorActionPreference = 'Stop'
$url = 'https://raw.githubusercontent.com/openai/whisper/86098128c0b4f24f0e2aa2994de830614b474227/tests/jfk.flac'
foreach ($version in @('1.1', '2.0')) {
    $handler = [Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = $false
    $handler.UseCookies = $false
    $client = [Net.Http.HttpClient]::new($handler)
    $client.Timeout = [TimeSpan]::FromSeconds(12)
    $message = [Net.Http.HttpRequestMessage]::new([Net.Http.HttpMethod]::Get, $url)
    $message.Version = [Version]$version
    $message.VersionPolicy = [Net.Http.HttpVersionPolicy]::RequestVersionExact
    $message.Headers.Range = [Net.Http.Headers.RangeHeaderValue]::new(0, 65535)
    $message.Headers.UserAgent.ParseAdd('Sondle (https://github.com/anurag-05-cmd/sondle)')
    $message.Headers.AcceptEncoding.ParseAdd('identity')
    $response = $null
    try {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $response = $client.SendAsync($message, [Net.Http.HttpCompletionOption]::ResponseHeadersRead).GetAwaiter().GetResult()
        $range = $response.Content.Headers.ContentRange
        $code = [int]$response.StatusCode
        $valid = ($code -eq 206 -and $range.From -eq 0 -and $range.To -eq 65535)
        [ordered]@{ requested=$version; negotiated=$response.Version.ToString(); status=$code; range_ok=$valid; headers_ms=$timer.ElapsedMilliseconds } | ConvertTo-Json -Compress
        if (!$valid) { break }
    } catch {
        [ordered]@{ requested=$version; result='UNVERIFIED'; kind=$_.Exception.GetType().Name } | ConvertTo-Json -Compress
        break
    } finally {
        if ($response) { $response.Dispose() }
        $message.Dispose()
        $client.Dispose()
    }
    Start-Sleep -Seconds 1
}
