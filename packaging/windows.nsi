Unicode true
SetCompressor /SOLID lzma
ManifestDPIAware true
!include LogicLib.nsh
Name "EngineX"
OutFile "${OUT}"
!ifdef SIGN
  !uninstfinalize '${SIGN} "%1"' = 0
!endif
Icon "${IN}\icon.ico"
UninstallIcon "${IN}\icon.ico"
; For this person only, so Windows asks for no password.
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\EngineX"
BrandingText " "
; No questions: the one page shows how far it is, and closes itself.
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
AutoCloseWindow true
ShowInstDetails nevershow
ShowUninstDetails nevershow
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "EngineX"
VIAddVersionKey FileDescription "EngineX"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey LegalCopyright "The EngineX authors"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\EngineX"
; A website can open EngineX with the link enginex://open. Nothing from the link reaches the program.
!define LINK "Software\Classes\enginex"
; Many Windows computers look for commands here, so "enginex" works in a terminal too.
!define COMMAND "$LOCALAPPDATA\Microsoft\WindowsApps\enginex.cmd"

; Windows does not let go of a program that is open.
!macro WaitUntilClosed
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\enginex.exe"
      ${ExitDo}
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\enginex.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "EngineX is open. Close its window and choose Retry." /SD IDCANCEL IDRETRY +2
    Abort
  ${Loop}
!macroend

Section
  !insertmacro WaitUntilClosed
  SetOutPath "$INSTDIR"
  Delete "$INSTDIR\enginex.json"
  File /r "${IN}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\EngineX.lnk" "$INSTDIR\enginex-window.exe" "" "$INSTDIR\icon.ico"
  ${If} ${FileExists} "$LOCALAPPDATA\Microsoft\WindowsApps\*.*"
    FileOpen $0 "${COMMAND}" w
    FileWrite $0 '@"%LOCALAPPDATA%\Programs\EngineX\enginex.exe" %*$\r$\n'
    FileClose $0
  ${EndIf}
  WriteRegStr HKCU "${LINK}" "" "URL:EngineX"
  WriteRegStr HKCU "${LINK}" "URL Protocol" ""
  WriteRegStr HKCU "${LINK}\DefaultIcon" "" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${LINK}\shell\open\command" "" '"$INSTDIR\enginex-window.exe"'
  WriteRegStr HKCU "${KEY}" "DisplayName" "EngineX"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${KEY}" "Publisher" "The EngineX authors"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ; A silent installation (/S) opens nothing.
  ${IfNot} ${Silent}
    ExecShell "" "$SMPROGRAMS\EngineX.lnk"
  ${EndIf}
SectionEnd

Section "Uninstall"
  !insertmacro WaitUntilClosed
  Delete "$INSTDIR\enginex.exe"
  Delete "$INSTDIR\enginex-window.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\enginex.json"
  Delete "$INSTDIR\licences\*.txt"
  Delete "$INSTDIR\licences\LICENSE"
  Delete "$INSTDIR\licences\NOTICE"
  RMDir "$INSTDIR\licences"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\EngineX.lnk"
  Delete "${COMMAND}"
  ; What EngineX kept: the connection, finished scenes, the small browser and ffmpeg.
  Delete "$LOCALAPPDATA\EngineX\connection.json"
  RMDir /r "$LOCALAPPDATA\EngineX\scenes"
  RMDir /r "$LOCALAPPDATA\EngineX\work"
  RMDir /r "$LOCALAPPDATA\EngineX\window"
  RMDir /r "$LOCALAPPDATA\EngineX\browser"
  RMDir /r "$LOCALAPPDATA\EngineX\ffmpeg"
  RMDir "$LOCALAPPDATA\EngineX"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "${LINK}"
SectionEnd
