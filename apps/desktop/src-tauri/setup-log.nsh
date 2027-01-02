; Lets the Windows installer keep a short log, so a setup that gets stuck or fails
; can be explained. Tauri includes this file near the top of its own script.

!define SETUP_LOG "$TEMP\ClipLilt-setup.log"

Var SetupLog
Var SetupWebview
Var SetupDay
Var SetupMonth
Var SetupYear
Var SetupWeekday
Var SetupHour
Var SetupMinute
Var SetupSecond

; A log that cannot be written must not stop the setup.
!macro SetupLog text
  ${GetTime} "" "L" $SetupDay $SetupMonth $SetupYear $SetupWeekday $SetupHour $SetupMinute $SetupSecond
  ClearErrors
  FileOpen $SetupLog "${SETUP_LOG}" a
  ${IfNot} ${Errors}
    FileSeek $SetupLog 0 END
    FileWrite $SetupLog "$SetupYear-$SetupMonth-$SetupDay $SetupHour:$SetupMinute:$SetupSecond ${text}$\r$\n"
    FileClose $SetupLog
  ${EndIf}
  ClearErrors
!macroend

; Sections run in the order they are declared, so this one is first.
Section "-SetupLog"
  DetailPrint "Setup log: ${SETUP_LOG}"
  ReadRegStr $SetupWebview HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuild"
  !insertmacro SetupLog "Setup started on Windows build $SetupWebview"

  ; The same places Tauri looks in.
  ReadRegStr $SetupWebview HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $SetupWebview == ""
    ReadRegStr $SetupWebview HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
  ${If} $SetupWebview == ""
    DetailPrint "This PC needs Microsoft WebView2. Its own window shows the download"
    !insertmacro SetupLog "WebView2 is missing, so Microsoft's installer is downloaded and started"
  ${Else}
    !insertmacro SetupLog "WebView2 $SetupWebview is already installed"
  ${EndIf}
  ; Tauri leaves the results of the WebView2 step in these two.
  StrCpy $0 ""
  StrCpy $1 ""
SectionEnd

!macro NSIS_HOOK_PREINSTALL
  !insertmacro SetupLog "WebView2 is ready. Closing ClipLilt if it runs, then installing version ${VERSION}"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro SetupLog "Finished"
!macroend

Function .onInstFailed
  !insertmacro SetupLog "Failed or cancelled. Last results: '$0' and '$1'"
  DetailPrint "Details are in ${SETUP_LOG}"
FunctionEnd
