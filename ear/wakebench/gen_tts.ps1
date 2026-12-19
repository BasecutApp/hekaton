# Speaks every job in a JSON list with the voices on this PC, one wav per job.
# Job: {"text": "...", "voice": "David|Zira|Mark|DavidM|ZiraM", "rate": "slow|medium|fast|x-fast|x-slow",
#       "pitch": "low|medium|high|x-low|x-high", "out": "C:/.../x.wav"}
param([string]$Jobs)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Media.SpeechSynthesis.SpeechSynthesizer, Windows.Media.SpeechSynthesis, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.DataReader, Windows.Storage.Streams, ContentType = WindowsRuntime]
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
        $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function Await($op, $type) { $t = $asTask.MakeGenericMethod($type).Invoke($null, @($op)); $null = $t.Wait(-1); $t.Result }

$desk = New-Object System.Speech.Synthesis.SpeechSynthesizer
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$one = New-Object Windows.Media.SpeechSynthesis.SpeechSynthesizer
$all = [Windows.Media.SpeechSynthesis.SpeechSynthesizer]::AllVoices
$deskName = @{ David = 'Microsoft David Desktop'; Zira = 'Microsoft Zira Desktop' }
$oneName = @{ Mark = 'Microsoft Mark'; DavidM = 'Microsoft David'; ZiraM = 'Microsoft Zira' }

$list = Get-Content -Raw -Encoding UTF8 $Jobs | ConvertFrom-Json
$n = 0
foreach ($j in $list) {
    if (Test-Path $j.out) { continue }
    $text = [System.Security.SecurityElement]::Escape($j.text)
    $body = "<prosody rate=`"$($j.rate)`" pitch=`"$($j.pitch)`">$text</prosody>"
    if ($deskName.ContainsKey($j.voice)) {
        $ssml = "<speak version=`"1.0`" xmlns=`"http://www.w3.org/2001/10/synthesis`" xml:lang=`"en-US`"><voice name=`"$($deskName[$j.voice])`">$body</voice></speak>"
        $desk.SetOutputToWaveFile($j.out, $fmt)
        $desk.SpeakSsml($ssml)
        $desk.SetOutputToNull()
    } else {
        $one.Voice = $all | Where-Object { $_.DisplayName -eq $oneName[$j.voice] } | Select-Object -First 1
        $ssml = "<speak version=`"1.0`" xmlns=`"http://www.w3.org/2001/10/synthesis`" xml:lang=`"en-US`">$body</speak>"
        $s = Await ($one.SynthesizeSsmlToStreamAsync($ssml)) ([Windows.Media.SpeechSynthesis.SpeechSynthesisStream])
        $size = [uint32]$s.Size
        $r = New-Object Windows.Storage.Streams.DataReader($s.GetInputStreamAt(0))
        $null = Await ($r.LoadAsync($size)) ([uint32])
        $bytes = New-Object byte[] $size
        $r.ReadBytes($bytes)
        [IO.File]::WriteAllBytes($j.out, $bytes)
        $r.Dispose(); $s.Dispose()
    }
    $n++
}
"spoke $n"
