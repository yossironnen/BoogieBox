; BoogieBox Server Windows Installer
; Built automatically by build-server-rust.bat (calls iscc with /DReleaseDir=<abs-path>).
; Manual build from repo root:
;   iscc "/DAppVersion=x.x.x" "/DReleaseDir=D:\path\to\Releases\boogiebox-x.x.x-win-rs" installer\boogiebox-server.iss
; Pass /DNoModelCache=1 when the release folder was built with --no-model-cache
; (build-server-rust.bat) so the Demucs model weights are excluded and the
; installer's own filename reflects that (BoogieMix setup then downloads the
; models itself on first use instead of using a pre-cached copy).

#ifndef AppVersion
  #error AppVersion must be passed explicitly, e.g. /DAppVersion=x.x.x - see the usage comment above.
#endif
#ifndef ReleaseDir
  #define ReleaseDir "..\Releases\boogiebox-" + AppVersion + "-win-rs"
#endif

[Setup]
; Fixed id (uninstall key "BoogieBox Server_is1"). It equals the AppName fallback every earlier installer
; used, so upgrades over GitHub and Microsoft Store installs keep matching. Never change it.
AppId=BoogieBox Server
AppName=BoogieBox Server
AppVersion={#AppVersion}
AppPublisher=BoogieBox
DefaultDirName={autopf}\BoogieBox
DefaultGroupName=BoogieBox
AllowNoIcons=yes
OutputDir=..\Releases
#ifdef NoModelCache
OutputBaseFilename=boogiebox-{#AppVersion}-win-nomodels-setup
#else
OutputBaseFilename=boogiebox-{#AppVersion}-win-setup
#endif
SetupIconFile=..\server-rs\crates\boogiebox-server\icons\boogiebox-server.ico
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Installs machine-wide to Program Files and prompts for elevation.
PrivilegesRequired=admin
DisableProgramGroupPage=yes
UninstallDisplayName=BoogieBox Server {#AppVersion}
UninstallDisplayIcon={app}\boogiebox.exe

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
; The file is UTF-8 with a BOM so Inno Setup reads the separators below correctly.
FinishedLabel=Setup has finished installing [name] on your computer. The application may be launched by selecting the installed shortcuts.%n%nBoogieMix deep analysis can be set up later in Settings › Advanced › BoogieMix.
FinishedLabelNoIcons=Setup has finished installing [name] on your computer.%n%nBoogieMix deep analysis can be set up later in Settings › Advanced › BoogieMix.

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked
Name: "startatlogin"; Description: "Start BoogieBox when I sign in"; GroupDescription: "Server startup:"
Name: "serviceinstall"; Description: "Install as a Windows &service"; GroupDescription: "Server startup:"; Flags: unchecked

[Dirs]
Name: "{commonappdata}\BoogieBox\logs"; Permissions: users-modify
; BoogieMix deep analysis is set up from Settings (boogiemix_setup.rs), not by this installer: the managed
; Python environment and the Demucs model cache live here so the tray user and the service account can write them.
Name: "{commonappdata}\BoogieBox\boogiemix"; Permissions: users-modify
Name: "{commonappdata}\BoogieBox\model-cache"; Permissions: users-modify

[Files]
Source: "{#ReleaseDir}\boogiebox-server.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\boogiebox.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\boogiebox-service.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\boogiebox-service.xml"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\start.bat"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ReleaseDir}\client\build\*"; DestDir: "{app}\client\build"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#ReleaseDir}\resources\*"; DestDir: "{app}\resources"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
; Vite asset names are content-hashed, so remove the prior packaged client before copying the new build.
Type: filesandordirs; Name: "{app}\client\build"
; Clean up Node.js runtime artifacts left by older Node SEA installs.
Type: filesandordirs; Name: "{app}\node_modules"
; Inno never removes a shortcut an earlier install created, so an upgrade that switches to the service (or turns
; off "Start at sign-in") would keep starting the tray server at sign-in next to it.
Type: files; Name: "{commonstartup}\BoogieBox Server.lnk"; Tasks: serviceinstall or not startatlogin

[UninstallDelete]
; BoogieMix deep analysis (2-5 GB): the environment from Settings, the model cache, and the environment older
; installers created inside the install folder. The library database is never touched.
Type: filesandordirs; Name: "{commonappdata}\BoogieBox\boogiemix"
Type: filesandordirs; Name: "{commonappdata}\BoogieBox\model-cache"
Type: filesandordirs; Name: "{app}\resources\Services\boogiemix\python\.venv"
; The service setup creates {app}\logs outside [Dirs]; remove it (and the install folder) once empty.
Type: dirifempty; Name: "{app}\logs"
Type: dirifempty; Name: "{app}"

[Icons]
; boogiebox.exe runs the server without a console window and shows a notification-area icon.
Name: "{group}\BoogieBox Server"; Filename: "{app}\boogiebox.exe"; WorkingDir: "{app}"; Comment: "Start the BoogieBox media server"
Name: "{group}\Uninstall BoogieBox Server"; Filename: "{uninstallexe}"
Name: "{commondesktop}\BoogieBox Server"; Filename: "{app}\boogiebox.exe"; WorkingDir: "{app}"; Tasks: desktopicon
Name: "{commonstartup}\BoogieBox Server"; Filename: "{app}\boogiebox.exe"; WorkingDir: "{app}"; Tasks: startatlogin and not serviceinstall

[Run]
Filename: "{app}\boogiebox.exe"; Description: "Start BoogieBox Server now"; Flags: nowait postinstall skipifsilent runasoriginaluser; WorkingDir: "{app}"; Tasks: not serviceinstall
; A silent upgrade (Microsoft Store update, /VERYSILENT) restarts the tray server it stopped.
Filename: "{app}\boogiebox.exe"; Flags: nowait runasoriginaluser; WorkingDir: "{app}"; Check: RestartTrayAfterSilentInstall

[Code]
var
  ServiceAccountModePage: TInputOptionWizardPage;
  ExistingServiceAccountPage: TInputQueryWizardPage;
  TrayWasRunning: Boolean;
  ServiceStoppedForUpgrade: Boolean;
  ServiceSetupFailed: Boolean;

function CoCreateGuid(var Guid: TGUID): Integer;
external 'CoCreateGuid@ole32.dll stdcall';

function StringFromGUID2(var Guid: TGUID; GuidString: String; GuidStringMax: Integer): Integer;
external 'StringFromGUID2@ole32.dll stdcall';

function RunFirewallCommand(Params: String): Boolean;
var
  ResultCode: Integer;
begin
  Result := Exec(ExpandConstant('{sys}\netsh.exe'), Params, '', SW_HIDE, ewWaitUntilTerminated, ResultCode) and (ResultCode = 0);
  Log('Firewall command exited with code ' + IntToStr(ResultCode) + ': netsh ' + Params);
end;

function EscapePowerShellSingleQuoted(Value: String): String;
begin
  StringChangeEx(Value, '''', '''''', True);
  Result := Value;
end;

function RunPowerShellScript(ScriptPath: String): Boolean;
var
  ResultCode: Integer;
begin
  // {sysnative}, not {sys}: Setup is a 32-bit process and Exec follows WOW64 redirection, so {sys} starts the
  // 32-bit PowerShell, which has no LocalAccounts cmdlets (Get-LocalUser) and breaks the service account helper.
  Result := Exec(
    ExpandConstant('{sysnative}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + ScriptPath + '"',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  ) and (ResultCode = 0);
  Log('PowerShell service helper exited with code ' + IntToStr(ResultCode) + '.');
end;

function RunServiceCommand(Params: String): Boolean;
var
  ResultCode: Integer;
begin
  Result := Exec(
    ExpandConstant('{app}\boogiebox-service.exe'),
    Params,
    ExpandConstant('{app}'),
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  ) and (ResultCode = 0);
end;

function NewGuidString(): String;
var
  Guid: TGUID;
  GuidString: String;
begin
  if CoCreateGuid(Guid) <> 0 then
    RaiseException('Could not generate a BoogieBox service account password.');
  SetLength(GuidString, 39);
  if StringFromGUID2(Guid, GuidString, 39) = 0 then
    RaiseException('Could not format a BoogieBox service account password.');
  Result := GuidString;
end;

function GenerateServicePassword(): String;
begin
  Result := 'Bb1!' + NewGuidString() + NewGuidString() + 'Zz9#';
end;

function RunServiceAccessHelper(ScriptBody: String): Boolean;
var
  Script: String;
  DiagnosticsPath: String;
  DiagnosticsDir: String;
  ScriptPath: String;
begin
  DiagnosticsDir := ExpandConstant('{commonappdata}\BoogieBox');
  DiagnosticsPath := DiagnosticsDir + '\installer-service.log';
  ScriptPath := ExpandConstant('{tmp}\boogiebox-service-account.ps1');
  Log('Writing BoogieBox service installer diagnostics to ' + DiagnosticsPath + '.');
  if not ForceDirectories(DiagnosticsDir) then
  begin
    Log('Could not create diagnostics directory ' + DiagnosticsDir + '.');
    Result := False;
    exit;
  end;
  SaveStringToFile(
    DiagnosticsPath,
    '[' + GetDateTimeString('yyyy-mm-dd hh:nn:ss', '-', ':') + '] Installer started service account helper.'#13#10,
    False
  );
  Script :=
    '$ErrorActionPreference = ''Stop''; ' +
    '$diagnostics = ''' + DiagnosticsPath + '''; ' +
    'New-Item -ItemType Directory -Force -Path (Split-Path -Parent $diagnostics) | Out-Null; ' +
    'Set-Content -Path $diagnostics -Value (''['' + (Get-Date -Format o) + ''] BoogieBox service account setup started.''); ' +
    'function Add-Diagnostic([string] $message) { Add-Content -Path $diagnostics -Value (''['' + (Get-Date -Format o) + ''] '' + $message) }; ' +
    'function Invoke-LoggedNative([string] $step, [scriptblock] $command) { Add-Diagnostic ($step + '' started.''); $previousErrorAction = $ErrorActionPreference; $ErrorActionPreference = ''Continue''; try { $output = & $command 2>&1; $exit = $LASTEXITCODE } finally { $ErrorActionPreference = $previousErrorAction }; Add-Diagnostic ($step + '' exit code: '' + $exit); foreach ($line in @($output)) { if ($null -ne $line -and $line.ToString().Trim() -ne '''') { Add-Diagnostic ($step + '': '' + $line.ToString()) } }; if ($exit -ne 0) { throw ($step + '' failed with exit code '' + $exit + ''.'') } }; ' +
    'try { ' + ScriptBody +
    'Add-Diagnostic ''BoogieBox service account setup completed.'' } catch { Add-Diagnostic (''ERROR: '' + $_.Exception.Message); Add-Diagnostic (''ERROR detail: '' + ($_ | Out-String).Trim()); throw }';
  if not SaveStringToFile(ScriptPath, Script, False) then
  begin
    Log('Could not write PowerShell service helper script to ' + ScriptPath + '.');
    Result := False;
    exit;
  end;
  Log('PowerShell service helper script written to ' + ScriptPath + '.');
  Result := RunPowerShellScript(ScriptPath);
  DeleteFile(ScriptPath);
end;

function GrantServiceFoldersBySid(ServiceSidExpression: String): String;
begin
  Result :=
    '$serviceSidGrant = ''*'' + ' + ServiceSidExpression + ' + '':(OI)(CI)M''; ' +
    '$paths = @(''' + ExpandConstant('{commonappdata}\BoogieBox') + ''', ''' + ExpandConstant('{app}\logs') + '''); ' +
    'foreach ($path in $paths) { Add-Diagnostic (''Grant folder access started: '' + $path); New-Item -ItemType Directory -Force -Path $path | Out-Null; Invoke-LoggedNative (''Grant folder access '' + $path) { & $env:SystemRoot\System32\icacls.exe $path ''/grant'' $serviceSidGrant } }; ';
end;

// The local service account also needs the library data folder chosen at first-run setup (dbFolder in
// boogiebox-config.json), or the service comes up asking for setup. Local paths only: UNC shares need an
// account the NAS knows, which is what the existing-account option is for.
function GrantDataFolderBySid(ServiceSidExpression: String): String;
begin
  Result :=
    '$configPath = "' + ExpandConstant('{commonappdata}\BoogieBox\boogiebox-config.json') + '"; ' +
    '$dbFolder = $null; ' +
    'if (Test-Path -LiteralPath $configPath) { try { $dbFolder = (Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json).dbFolder } catch { Add-Diagnostic ("Could not read " + $configPath + ": " + $_.Exception.Message) } }; ' +
    'if (-not $dbFolder) { Add-Diagnostic "No data folder configured yet." } ' +
    'elseif ($dbFolder.StartsWith("\\")) { Add-Diagnostic ("Data folder is a network share, not granted: " + $dbFolder) } ' +
    'elseif (-not (Test-Path -LiteralPath $dbFolder -PathType Container)) { Add-Diagnostic ("Data folder not found, not granted: " + $dbFolder) } ' +
    'else { $dataGrant = "*" + ' + ServiceSidExpression + ' + ":(OI)(CI)M"; Invoke-LoggedNative ("Grant data folder access " + $dbFolder) { & $env:SystemRoot\System32\icacls.exe $dbFolder "/grant" $dataGrant } }; ';
end;

// Uninstall: undoes what CreateOrUpdateServiceAccount granted the account (folder ACEs, data folder ACE, Log on as a
// service), so no unknown SIDs are left behind once it is deleted. Best effort: each step only logs a failure.
function RevokeServiceAccessBySid(ServiceSidExpression: String): String;
begin
  Result :=
    '$revokeSid = ' + ServiceSidExpression + '; ' +
    '$revokePaths = @(''' + ExpandConstant('{commonappdata}\BoogieBox') + ''', ''' + ExpandConstant('{app}\logs') + '''); ' +
    '$configPath = "' + ExpandConstant('{commonappdata}\BoogieBox\boogiebox-config.json') + '"; ' +
    'if (Test-Path -LiteralPath $configPath) { try { $revokeData = (Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json).dbFolder; if ($revokeData -and -not $revokeData.StartsWith("\\")) { $revokePaths += $revokeData } } catch { Add-Diagnostic ("Could not read " + $configPath + ": " + $_.Exception.Message) } }; ' +
    'foreach ($path in $revokePaths) { if (Test-Path -LiteralPath $path) { try { Invoke-LoggedNative ("Revoke folder access " + $path) { & $env:SystemRoot\System32\icacls.exe $path "/remove" ("*" + $revokeSid) } } catch { Add-Diagnostic ("Revoke folder access warning: " + $_.Exception.Message) } } }; ' +
    '$rightsDir = Join-Path $env:TEMP ("boogiebox-rights-" + [guid]::NewGuid().ToString("N")); ' +
    'New-Item -ItemType Directory -Path $rightsDir | Out-Null; ' +
    'try { ' +
      '$exported = Join-Path $rightsDir "export.inf"; ' +
      'Invoke-LoggedNative "Export user rights" { secedit.exe /export /cfg $exported /areas USER_RIGHTS /quiet }; ' +
      '$current = @(Get-Content -LiteralPath $exported | Where-Object { $_ -match "^SeServiceLogonRight\s*=" }); ' +
      '$holders = if ($current.Count -gt 0) { @(($current[0] -split "=", 2)[1].Split(",") | ForEach-Object { $_.Trim() } | Where-Object { $_ }) } else { @() }; ' +
      'if ($holders -notcontains ("*" + $revokeSid)) { Add-Diagnostic "Log on as a service was not granted; nothing to revoke." } ' +
      'else { ' +
        '$kept = @($holders | Where-Object { $_ -ne ("*" + $revokeSid) }); ' +
        '$revokeInf = Join-Path $rightsDir "revoke.inf"; ' +
        'Set-Content -LiteralPath $revokeInf -Encoding Unicode -Value @("[Unicode]", "Unicode=yes", "[Version]", "signature=`"`$CHICAGO`$`"", "Revision=1", "[Privilege Rights]", ("SeServiceLogonRight = " + ($kept -join ","))); ' +
        '$revokeDb = Join-Path $rightsDir "revoke.sdb"; ' +
        'Invoke-LoggedNative "Revoke Log on as a service" { secedit.exe /configure /db $revokeDb /cfg $revokeInf /areas USER_RIGHTS /quiet }; ' +
        'Add-Diagnostic "Log on as a service revoked." ' +
      '} ' +
    '} catch { Add-Diagnostic ("Revoke Log on as a service warning: " + $_.Exception.Message) } ' +
    'finally { Remove-Item -LiteralPath $rightsDir -Recurse -Force -ErrorAction SilentlyContinue }; ';
end;

// Uninstall: removes the local .\BoogieBoxService account (and its profile) only when the installer created it,
// recognised by the description CreateOrUpdateServiceAccount sets. An existing account the user chose is kept.
function RemoveInstallerServiceAccount(): Boolean;
begin
  Result := RunServiceAccessHelper(
    '$user = Get-LocalUser -Name "BoogieBoxService" -ErrorAction SilentlyContinue; ' +
    'if ($null -eq $user) { Add-Diagnostic "No BoogieBoxService account to remove." } ' +
    'elseif ($user.Description -ne "BoogieBox media server service account") { Add-Diagnostic "BoogieBoxService was not created by BoogieBox; kept." } ' +
    'else { ' +
      '$accountSid = $user.SID.Value; ' +
      RevokeServiceAccessBySid('$accountSid') +
      // Windows often keeps a service account's profile hive loaded after the service is gone (sharing
      // violation) until the next restart. Retry briefly, then leave a one-time SYSTEM startup task that removes
      // the profile and deletes itself. The account is removed either way.
      '$profileRemoved = $false; ' +
      'for ($try = 1; ($try -le 5) -and (-not $profileRemoved); $try++) { ' +
        'try { Get-CimInstance -ClassName Win32_UserProfile | Where-Object { $_.SID -eq $accountSid } | Remove-CimInstance -ErrorAction Stop; $profileRemoved = $true } ' +
        'catch { if ($try -eq 5) { Add-Diagnostic ("BoogieBoxService profile still in use: " + $_.Exception.Message) } else { Start-Sleep -Seconds 2 } } ' +
      '}; ' +
      'if (-not $profileRemoved) { ' +
        '$cleanupTask = "BoogieBox profile cleanup " + $accountSid; ' +
        '$cleanup = "Get-CimInstance -ClassName Win32_UserProfile | Where-Object { `$_.SID -eq ''" + $accountSid + "'' } | Remove-CimInstance; Unregister-ScheduledTask -TaskName ''" + $cleanupTask + "'' -Confirm:`$false"; ' +
        '$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($cleanup)); ' +
        '$action = New-ScheduledTaskAction -Execute ($env:SystemRoot + "\System32\WindowsPowerShell\v1.0\powershell.exe") -Argument ("-NoProfile -NonInteractive -EncodedCommand " + $encoded); ' +
        'Register-ScheduledTask -TaskName $cleanupTask -Action $action -Trigger (New-ScheduledTaskTrigger -AtStartup) -User "SYSTEM" -RunLevel Highest -Force | Out-Null; ' +
        'Add-Diagnostic ("BoogieBoxService profile is removed at the next restart (task " + $cleanupTask + ").") ' +
      '}; ' +
      'Remove-LocalUser -SID $accountSid; ' +
      'Add-Diagnostic ("BoogieBoxService account removed; profile removed now: " + $profileRemoved) ' +
    '}; ');
end;

function CreateOrUpdateServiceAccount(Password: String): Boolean;
var
  ScriptBody: String;
  EscapedPassword: String;
begin
  EscapedPassword := EscapePowerShellSingleQuoted(Password);
  ScriptBody :=
    '$password = ''' + EscapedPassword + '''; ' +
    '$securePassword = ConvertTo-SecureString $password -AsPlainText -Force; ' +
    '$user = Get-LocalUser -Name ''BoogieBoxService'' -ErrorAction SilentlyContinue; Add-Diagnostic (''BoogieBoxService account exists: '' + ($null -ne $user)); ' +
    'if ($null -eq $user) { Add-Diagnostic ''Create local user started.''; New-LocalUser -Name ''BoogieBoxService'' -Password $securePassword -AccountNeverExpires -PasswordNeverExpires -UserMayNotChangePassword -Description ''BoogieBox media server service account'' | Out-Null; Add-Diagnostic ''Create local user completed.'' } ' +
    'else { Add-Diagnostic ''Set local user password started.''; Set-LocalUser -Name ''BoogieBoxService'' -Password $securePassword -PasswordNeverExpires $true; Add-Diagnostic ''Set local user password completed.'' }; ' +
    'Add-Diagnostic ''Enable local user started.''; Enable-LocalUser -Name ''BoogieBoxService''; Add-Diagnostic ''Enable local user completed.''; ' +
    '$serviceUser = Get-LocalUser -Name ''BoogieBoxService''; Add-Diagnostic (''BoogieBoxService SID resolved: '' + $serviceUser.SID.Value); ' +
    'Add-Diagnostic ''ADSI metadata update started.''; try { $user = [ADSI](''WinNT://'' + $env:COMPUTERNAME + ''/BoogieBoxService,user''); $user.Put(''Description'', ''BoogieBox media server service account''); $user.Put(''UserFlags'', ([int]$user.Get(''UserFlags'') -bor 0x10000 -bor 0x40) -band (-bnot 0x2)); $user.SetInfo(); Add-Diagnostic ''ADSI metadata update completed.'' } catch { Add-Diagnostic (''ADSI metadata update warning: '' + $_.Exception.Message) }; ' +
    GrantServiceFoldersBySid('$serviceUser.SID.Value') +
    GrantDataFolderBySid('$serviceUser.SID.Value');
  Result := RunServiceAccessHelper(ScriptBody);
end;

function GrantExistingServiceAccountAccess(UserName: String): Boolean;
var
  ScriptBody: String;
  EscapedUserName: String;
begin
  EscapedUserName := EscapePowerShellSingleQuoted(UserName);
  ScriptBody :=
    '$serviceAccount = ''' + EscapedUserName + '''; ' +
    'Add-Diagnostic (''Resolve existing service account SID started: '' + $serviceAccount); ' +
    'if ($serviceAccount.StartsWith(''.\'')) { ' +
    '$localUserName = $serviceAccount.Substring(2); if ($localUserName -eq '''') { throw ''Existing local service account name is empty.'' }; ' +
    '$localUser = Get-LocalUser -Name $localUserName -ErrorAction Stop; $serviceSid = $localUser.SID.Value ' +
    '} else { $serviceSid = ([System.Security.Principal.NTAccount] $serviceAccount).Translate([System.Security.Principal.SecurityIdentifier]).Value }; ' +
    'Add-Diagnostic (''Existing service account SID resolved: '' + $serviceSid); ' +
    GrantServiceFoldersBySid('$serviceSid');
  Result := RunServiceAccessHelper(ScriptBody);
end;

// Grants $serviceAccount "Log on as a service" (SeServiceLogonRight). Win32_Service.Change sets the logon but,
// unlike services.msc, doesn't grant the right, so the service would fail to start with a logon failure (7041).
// secedit merges the account into the existing holders; nothing else in the user rights changes.
function GrantServiceLogonRight(): String;
begin
  Result :=
    '$rightsAccount = if ($serviceAccount.StartsWith(".\")) { $env:COMPUTERNAME + $serviceAccount.Substring(1) } else { $serviceAccount }; ' +
    '$serviceSid = ([System.Security.Principal.NTAccount] $rightsAccount).Translate([System.Security.Principal.SecurityIdentifier]).Value; ' +
    '$rightsDir = Join-Path $env:TEMP ("boogiebox-rights-" + [guid]::NewGuid().ToString("N")); ' +
    'New-Item -ItemType Directory -Path $rightsDir | Out-Null; ' +
    'try { ' +
      '$exported = Join-Path $rightsDir "export.inf"; ' +
      'Invoke-LoggedNative "Export user rights" { secedit.exe /export /cfg $exported /areas USER_RIGHTS /quiet }; ' +
      '$current = @(Get-Content -LiteralPath $exported | Where-Object { $_ -match "^SeServiceLogonRight\s*=" }); ' +
      '$holders = if ($current.Count -gt 0) { ($current[0] -split "=", 2)[1].Trim() } else { "" }; ' +
      'if (@($holders -split "," | ForEach-Object { $_.Trim() }) -contains ("*" + $serviceSid)) { Add-Diagnostic "Log on as a service already granted." } ' +
      'else { ' +
        '$holders = if ($holders) { $holders + ",*" + $serviceSid } else { "*" + $serviceSid }; ' +
        '$grantInf = Join-Path $rightsDir "grant.inf"; ' +
        'Set-Content -LiteralPath $grantInf -Encoding Unicode -Value @("[Unicode]", "Unicode=yes", "[Version]", "signature=`"`$CHICAGO`$`"", "Revision=1", "[Privilege Rights]", ("SeServiceLogonRight = " + $holders)); ' +
        '$grantDb = Join-Path $rightsDir "grant.sdb"; ' +
        'Invoke-LoggedNative "Grant Log on as a service" { secedit.exe /configure /db $grantDb /cfg $grantInf /areas USER_RIGHTS /quiet }; ' +
        'Add-Diagnostic "Log on as a service granted." ' +
      '} ' +
    '} finally { Remove-Item -LiteralPath $rightsDir -Recurse -Force -ErrorAction SilentlyContinue }; ';
end;

function ConfigureServiceLogon(UserName: String; Password: String): Boolean;
var
  ScriptBody: String;
  EscapedUserName: String;
  EscapedPassword: String;
begin
  EscapedUserName := EscapePowerShellSingleQuoted(UserName);
  EscapedPassword := EscapePowerShellSingleQuoted(Password);
  ScriptBody :=
    '$serviceAccount = ''' + EscapedUserName + '''; ' +
    '$password = ''' + EscapedPassword + '''; ' +
    GrantServiceLogonRight() +
    'Add-Diagnostic (''Configure service logon started: '' + $serviceAccount); ' +
    '$service = Get-CimInstance -ClassName Win32_Service -Filter ''Name = "BoogieBoxServer"'' -ErrorAction Stop; ' +
    '$result = Invoke-CimMethod -InputObject $service -MethodName Change -Arguments @{ StartName = $serviceAccount; StartPassword = $password }; ' +
    'Add-Diagnostic (''Configure service logon return code: '' + $result.ReturnValue); ' +
    'if ($result.ReturnValue -ne 0) { throw (''Configure service logon failed with Win32_Service.Change return code '' + $result.ReturnValue + ''.'') }; ';
  Result := RunServiceAccessHelper(ScriptBody);
end;

function InstallBoogieBoxService(UserName: String; Password: String): Boolean;
begin
  RunServiceCommand('stop');
  RunServiceCommand('uninstall');
  Result := RunServiceCommand('install');
  if Result then
    Result := ConfigureServiceLogon(UserName, Password);
  if Result then
    Result := RunServiceCommand('start');
end;

procedure RemoveBoogieBoxService();
begin
  RunServiceCommand('stop');
  RunServiceCommand('uninstall');
end;

// Stops the tray launcher (and the server it runs) in this session so its files can be replaced or removed.
procedure StopTrayLauncher();
var
  ResultCode: Integer;
begin
  if FileExists(ExpandConstant('{app}\boogiebox.exe')) then
    Exec(ExpandConstant('{app}\boogiebox.exe'), '--exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

// The service locks boogiebox-server.exe, so an upgrade stops it before copying and starts it again after.
procedure StopServiceForUpgrade();
begin
  ServiceStoppedForUpgrade := False;
  if FileExists(ExpandConstant('{app}\boogiebox-service.exe')) then
    ServiceStoppedForUpgrade := RunServiceCommand('stop');
  Log('Service stopped for upgrade: ' + IntToStr(Ord(ServiceStoppedForUpgrade)) + '.');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  TrayWasRunning := FindWindowByClassName('BoogieBoxTrayWindow') <> 0;
  StopTrayLauncher();
  StopServiceForUpgrade();
  Result := '';
end;

function RestartTrayAfterSilentInstall(): Boolean;
begin
  Result := WizardSilent and TrayWasRunning and not WizardIsTaskSelected('serviceinstall');
end;

// The account the installed service runs as ('' when there is no service). Upgrades start from it, so a
// silent upgrade never swaps an existing account for the local .\BoogieBoxService one.
function InstalledServiceAccount(): String;
begin
  if not RegQueryStringValue(HKLM, 'SYSTEM\CurrentControlSet\Services\BoogieBoxServer', 'ObjectName', Result) then
    Result := '';
end;

procedure InitializeWizard();
var
  ServiceAccount: String;
begin
  ServiceAccountModePage := CreateInputOptionPage(
    wpSelectTasks,
    'BoogieBox Service Account',
    'Choose the Windows account for the service.',
    'The default local BoogieBox account is good for local folders. Choose an existing account when UNC media shares need Windows or NAS credentials.',
    True,
    False
  );
  ServiceAccountModePage.Add('Create or update local .\BoogieBoxService with an installer-generated password');
  ServiceAccountModePage.Add('Use an existing Windows account for UNC library access');
  ServiceAccount := InstalledServiceAccount();
  if (ServiceAccount = '') or (CompareText(ServiceAccount, '.\BoogieBoxService') = 0) then
    ServiceAccountModePage.SelectedValueIndex := 0
  else
    ServiceAccountModePage.SelectedValueIndex := 1;

  ExistingServiceAccountPage := CreateInputQueryPage(
    ServiceAccountModePage.ID,
    'Existing Service Account',
    'Enter credentials for the Windows account that should run BoogieBox.',
    'Use DOMAIN\User, COMPUTER\User, or .\User. Grant that account access to UNC shares and external BoogieBox data folders.'
  );
  ExistingServiceAccountPage.Add('Account:', False);
  ExistingServiceAccountPage.Add('Password:', True);
  ExistingServiceAccountPage.Add('Confirm password:', True);
  if ServiceAccountModePage.SelectedValueIndex = 1 then
    ExistingServiceAccountPage.Values[0] := ServiceAccount;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result :=
    ((PageID = ServiceAccountModePage.ID) and (not WizardIsTaskSelected('serviceinstall'))) or
    ((PageID = ExistingServiceAccountPage.ID) and
      ((not WizardIsTaskSelected('serviceinstall')) or (ServiceAccountModePage.SelectedValueIndex = 0)));
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = ExistingServiceAccountPage.ID then
  begin
    if ExistingServiceAccountPage.Values[0] = '' then
    begin
      MsgBox('Enter the Windows account that should run the BoogieBox service.', mbError, MB_OK);
      Result := False;
    end
    else if (Pos('"', ExistingServiceAccountPage.Values[0]) > 0) or (Pos('"', ExistingServiceAccountPage.Values[1]) > 0) then
    begin
      MsgBox('The existing service account name and password cannot contain a double quote.', mbError, MB_OK);
      Result := False;
    end
    else if ExistingServiceAccountPage.Values[1] = '' then
    begin
      MsgBox('Enter the existing service account password.', mbError, MB_OK);
      Result := False;
    end
    else if ExistingServiceAccountPage.Values[1] <> ExistingServiceAccountPage.Values[2] then
    begin
      MsgBox('The existing service account passwords do not match.', mbError, MB_OK);
      Result := False;
    end;
  end;
end;

procedure RefreshFirewallRule();
var
  AppExe: String;
begin
  AppExe := ExpandConstant('{app}\boogiebox-server.exe');
  RunFirewallCommand('advfirewall firewall delete rule name="BoogieBox Server"');
  RunFirewallCommand('advfirewall firewall delete rule name="BoogieBox Server (LAN discovery)"');
  if not RunFirewallCommand('advfirewall firewall add rule name="BoogieBox Server" dir=in action=allow program="' + AppExe + '" enable=yes protocol=TCP profile=any') then
    Log('Could not create Windows Firewall allow rule for ' + AppExe + '.');
  { Play On / DLNA: SSDP announcements (UDP 1900) and search replies to ephemeral ports, from the local subnet only. }
  if not RunFirewallCommand('advfirewall firewall add rule name="BoogieBox Server (LAN discovery)" dir=in action=allow program="' + AppExe + '" enable=yes protocol=UDP remoteip=localsubnet profile=any') then
    Log('Could not create Windows Firewall UDP discovery rule for ' + AppExe + '.');
end;

procedure RemoveFirewallRule();
var
  AppExe: String;
begin
  AppExe := ExpandConstant('{app}\boogiebox-server.exe');
  RunFirewallCommand('advfirewall firewall delete rule name="BoogieBox Server" program="' + AppExe + '"');
  RunFirewallCommand('advfirewall firewall delete rule name="BoogieBox Server (LAN discovery)" program="' + AppExe + '"');
end;

procedure SetUpService();
var
  ServicePassword: String;
  ServiceUserName: String;
begin
  if ServiceAccountModePage.SelectedValueIndex = 0 then
  begin
    ServiceUserName := '.\BoogieBoxService';
    ServicePassword := GenerateServicePassword();
    if not CreateOrUpdateServiceAccount(ServicePassword) then
      RaiseException('Could not create or update .\BoogieBoxService. See ' + ExpandConstant('{commonappdata}\BoogieBox\installer-service.log') + '.');
  end
  else if WizardSilent and (ExistingServiceAccountPage.Values[1] = '') then
  begin
    // Silent upgrade of a service on an existing account: there is no password to register it again,
    // so keep the configured logon and only start the service.
    if not RunServiceCommand('start') then
      RaiseException('Could not start the BoogieBox Windows service.');
    exit;
  end
  else
  begin
    ServiceUserName := ExistingServiceAccountPage.Values[0];
    ServicePassword := ExistingServiceAccountPage.Values[1];
    if not GrantExistingServiceAccountAccess(ServiceUserName) then
      RaiseException('Could not grant the existing service account BoogieBox folder access. See ' + ExpandConstant('{commonappdata}\BoogieBox\installer-service.log') + '.');
  end;
  if not InstallBoogieBoxService(ServiceUserName, ServicePassword) then
    RaiseException('Could not install the BoogieBox Windows service.');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    RefreshFirewallRule();
    if WizardIsTaskSelected('serviceinstall') then
    begin
      try
        SetUpService();
      except
        // Files are already in place, so Setup still finishes, but a silent run (Store, scripted) must not
        // report success: GetCustomSetupExitCode turns this into a non-zero exit code.
        ServiceSetupFailed := True;
        Log('Service setup failed: ' + GetExceptionMessage);
        SuppressibleMsgBox(GetExceptionMessage, mbError, MB_OK, IDOK);
      end;
    end
    else if ServiceStoppedForUpgrade then
      RunServiceCommand('start');
  end;
end;

// Exit code when the files installed but the Windows service could not be set up (0-8 are Inno's own).
function GetCustomSetupExitCode(): Integer;
begin
  if ServiceSetupFailed then
    Result := 10
  else
    Result := 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    StopTrayLauncher();
    RemoveBoogieBoxService();
    if not RemoveInstallerServiceAccount() then
      Log('Could not remove the BoogieBoxService account. See ' + ExpandConstant('{commonappdata}\BoogieBox\installer-service.log') + '.');
    RemoveFirewallRule();
  end;
end;
