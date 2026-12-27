param([string]$Zig="",[string]$Output="WordTools.exe")
$ErrorActionPreference='Stop'
if(!$Zig){$c=Get-Command zig -ErrorAction SilentlyContinue;if($c){$Zig=$c.Source}else{$Zig=Join-Path $env:LOCALAPPDATA 'Programs\QQMusicTaskbarBuildTools\zig-x86_64-windows-0.15.2\zig.exe'}}
if(!(Test-Path -LiteralPath $Zig)){throw 'Install Zig 0.15.2 or pass -Zig.'}
& $Zig c++ -target x86_64-windows-gnu -Os -s -municode '-Wl,--subsystem,windows' -o $Output (Join-Path $PSScriptRoot 'word_tools.cpp') -luser32 -lgdi32 -lshell32 -lole32 -lwinhttp -lcrypt32 -luuid
if($LASTEXITCODE){throw 'WordTools build failed'}
