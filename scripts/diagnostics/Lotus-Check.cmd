@echo off
setlocal
title Lotus compatibility check
echo Lotus 1.3 - desktop compatibility check - 26H2
echo Read only. No installation, downloads or sign-in changes.
echo.
set "ps=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if exist "%SystemRoot%\Sysnative\WindowsPowerShell\v1.0\powershell.exe" set "ps=%SystemRoot%\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
"%ps%" -NoLogo -NoProfile -NonInteractive -Command ^
 "$ErrorActionPreference='Stop';" ^
 "try {" ^
 "$os=Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion';" ^
 "$arch=(Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE;" ^
 "$edition=if($os.EditionID -like 'Core*'){'Home ('+$os.EditionID+')'}else{$os.EditionID};" ^
 "Write-Host ('Windows: {0}  {1}  build {2}.{3}  {4}' -f $edition,$os.DisplayVersion,$os.CurrentBuildNumber,$os.UBR,$arch);" ^
 "$ok=([int]$os.CurrentBuildNumber -ge 22000 -and $arch -eq 'AMD64' -and [Environment]::Is64BitProcess);" ^
 "if(!$ok){Write-Host 'STOP: this package targets x64 Windows 11.';exit 2};" ^
 "$key=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Policies\System');" ^
 "$busy=$null -ne $key -and $key.GetValueNames() -contains 'Shell';" ^
 "if($busy){Write-Host 'Custom shell policy: already set. Do not overwrite.'}else{Write-Host 'Custom shell policy: no user selection found.'};" ^
 "if($os.EditionID -like 'Core*'){Write-Host 'Home: Microsoft does not list this policy for Home. Sign-in unverified.'}else{Write-Host 'Sign-in behaviour: untested. No shell was launched.'};" ^
 "function CheckFile($path,$expected,[switch]$details){try{if(!(Test-Path -LiteralPath $path -PathType Leaf)){return 'missing'};$hash=(Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash;if($details){$info=[Diagnostics.FileVersionInfo]::GetVersionInfo($path);Write-Host ('  {0}  {1}.{2}.{3}.{4}' -f $name,$info.FileMajorPart,$info.FileMinorPart,$info.FileBuildPart,$info.FilePrivatePart);Write-Host ('  SHA256 '+$hash)};if($expected -eq $hash){return 'match'};return 'different'}catch{return 'unreadable'}};" ^
 "function CheckShell($name,$expected,$ids){" ^
 "$path=Join-Path ([Environment]::SystemDirectory) $name;$status=CheckFile $path $expected -details;$count=0;" ^
 "foreach($id in $ids){try{$k=[Microsoft.Win32.Registry]::ClassesRoot.OpenSubKey(('CLSID\{'+$id+'}\InprocServer32'));if($null -ne $k){$file=$k.GetValue('',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames);$k.Close();if($file -eq $path -or $file -eq ([string][char]37+'SystemRoot'+[char]37+'\System32\'+$name)){$count++}}}catch{}};" ^
 "Write-Host ('  {0}, registrations {1}/{2}' -f $status,$count,$ids.Count);return ($status -eq 'match' -and $count -eq $ids.Count)};" ^
 "function Component($name,$expected){$result=CheckFile (Join-Path ([Environment]::SystemDirectory) $name) $expected -details;Write-Host ('  '+$result);return $result};" ^
 "Write-Host '';Write-Host 'Desktop icons and wallpaper';$browser=Component 'shell32.dll' '896F4AEB5B662316C27D1CBBE11AF16FD9D7CBB8B0C92047DD90E9F20E986CE3';" ^
 "Write-Host 'Packaged startup DLL';$tasks=Component 'Windows.ApplicationModel.dll' '1EEE4DE683C799D10A37AD87E787D9C93B498826643D41354DCA470AD02415BF';" ^
 "$registered=0;foreach($class in 'StartupTaskInternal','StartupTaskActivator'){try{$k=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SOFTWARE\Microsoft\WindowsRuntime\ActivatableClassId\Windows.ApplicationModel.Internal.'+$class);if($k){if($k.GetValue('ActivationType') -eq 0 -and $k.GetValue('DllPath') -eq (Join-Path ([Environment]::SystemDirectory) 'Windows.ApplicationModel.dll')){$registered++};$k.Close()}}catch{}};Write-Host ('  startup registrations {0}/2' -f $registered);" ^
 "Write-Host 'Native service controller';" ^
 "$a=CheckShell 'twinui.dll' '06BDC47D3542466C2A78F6D84E6542EBD8E399D1EA6CDD2852A7A659B17228A8' @('0363215c-3b87-4c3d-8300-ff3fd3e02b91','205447d9-4af1-4f97-a773-e10ff2e44ead','f94cdf40-02d6-4e79-89f7-b5357f3b1a39','a919ea73-490e-4d5c-9ba7-97cbc73119fe','a894ca92-2e31-4af2-bc7e-41079a8e5be9');" ^
 "$b=CheckShell 'twinui.pcshell.dll' '9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E' @('85d88658-cfdb-4f51-ad06-4dac60cb5afb','8f70ded9-9e4e-4cd1-8547-c83666d055e3');" ^
 "$c=CheckShell 'Windows.ImmersiveShell.ServiceProvider.dll' '113D14FAFEE870DABAB619350AB1E4A557212BDCF7DEDF6D597CE7E451219476' @('23650f94-13b8-4f39-b2c3-817e6564a756','4075b76f-fcdc-43b6-b0b9-5a005b38b335');" ^
 "$root=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Lotus\native-symbols';" ^
 "$d=CheckFile (Join-Path $root 'twinui.pcshell.pdb\21EBF8C7535EEFCFFBA43869628C0C281\twinui.pcshell.pdb') '4AD8DC221EEE815D5BC8AFB3AE02EFB6A24928245832DDE87ADBD82F762E2579';" ^
 "$e=CheckFile (Join-Path $root 'Windows.ImmersiveShell.ServiceProvider.pdb\2A31853F6F12197771A606FD8E9F08571\Windows.ImmersiveShell.ServiceProvider.pdb') '16312B262383EDC41C11234E84B94D730936DF6A483FD2646BBD84CBB4AA020D';" ^
 "if(!($a -and $b -and $c)){Write-Host 'Native controller unverified. Desktop and startup checks are independent. Leave Explorer selected.';exit 2};" ^
 "Write-Host '';Write-Host ('Lotus symbol cache: desktop {0}, service provider {1}' -f $d,$e);Write-Host 'Missing symbols are expected on a new PC.';Write-Host '';" ^
 "if($d -ne 'match' -or $e -ne 'match'){Write-Host 'Controller DLLs match. Native service files still needed.';exit 3};" ^
 "if($browser -ne 'match' -or $tasks -ne 'match' -or $registered -ne 2){Write-Host 'Desktop or startup checks incomplete. Leave Explorer selected.';exit 2};" ^
 "Write-Host '26H2 controller files match. Sign-in and desktop features are untested.';" ^
 "}catch{Write-Host 'Check incomplete. Windows could not report the required information.';exit 1}"
set "result=%errorlevel%"
echo.
if not "%~1"=="--no-pause" pause
exit /b %result%
