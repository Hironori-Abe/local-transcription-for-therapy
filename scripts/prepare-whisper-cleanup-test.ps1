# Creates harmless build-info files that the real LoTT cleanup already recognizes.
# Run this with LoTT closed, then start it normally via npm run tauri:dev.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$repo = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
$model = Join-Path $repo 'python_sidecar/models/cohere-transcribe-2.0/cohere-transcribe-2.0-Q8_0.gguf'
$runner = Join-Path $repo 'python_sidecar/speech-engines/cohere/bin/lott-cohere.exe'
if (!(Test-Path -LiteralPath $runner -PathType Leaf) -or
    !(Test-Path -LiteralPath $model -PathType Leaf) -or
    (Get-Item -LiteralPath $model).Length -ne 2352361856) {
    throw 'Complete the Cohere setup before preparing the cleanup test.'
}

$content = 'LoTT disposable Whisper cleanup fixture. This is not an engine or model.'
$utf8 = [Text.UTF8Encoding]::new($false)
$bytes = $utf8.GetBytes($content)

foreach ($relativeDir in @(
    'python_sidecar/speech-engines/whisper',
    'src-tauri/resources/speech-engines/whisper'
)) {
    $directory = $repo
    foreach ($part in $relativeDir.Split('/')) {
        $directory = Join-Path $directory $part
        $item = Get-Item -LiteralPath $directory -Force -ErrorAction SilentlyContinue
        if ($null -eq $item) {
            $item = [IO.Directory]::CreateDirectory($directory)
        }
        if (!$item.PSIsContainer -and $item -isnot [IO.DirectoryInfo]) {
            throw "Expected a directory: $directory"
        }
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Cannot prepare a fixture through a link: $directory"
        }
    }

    $file = Join-Path $directory 'BUILD_INFO.txt'
    $existing = Get-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue
    if ($null -ne $existing) {
        if (!$existing.PSIsContainer -and !($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
            $existing.Length -eq $bytes.Length -and [IO.File]::ReadAllText($file, $utf8) -ceq $content) {
            Write-Output "Already prepared: $relativeDir/BUILD_INFO.txt"
        } else {
            Write-Output "Existing file left intact: $relativeDir/BUILD_INFO.txt"
        }
        continue
    }

    $stream = [IO.File]::Open($file, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
    try {
        $stream.Write($bytes, 0, $bytes.Length)
    } finally {
        $stream.Dispose()
    }
    Write-Output "Prepared: $relativeDir/BUILD_INFO.txt"
}

Write-Output 'Start LoTT with npm run tauri:dev. The Yes button removes the discovered files.'
