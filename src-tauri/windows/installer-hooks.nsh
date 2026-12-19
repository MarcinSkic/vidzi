; Hooks for Tauri's NSIS installer (`bundle.windows.nsis.installerHooks` in tauri.conf.json).
;
; Adds a "Start Vidzi with Windows" checkbox to the last page, under "Run" and "Create desktop
; shortcut". Every manual installation asks again and the answer always wins over the old state.
; Passive and silent installs (`/P`, `/S`) skip the last page, so they leave autostart as it is.
; Uninstalling removes the `Run` entry; that is already in Tauri's own script.

!define AUTOSTART_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
; Where Task Manager and Windows Settings keep the "Disabled" switch of a `Run` entry.
!define AUTOSTART_APPROVED_KEY "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

Var AutostartCheckbox
Var AutostartChecked

; Inserted by Tauri's script right before the last page is declared. The functions live inside
; the macro because MUI_TEXTCOLOR / MUI_BGCOLOR do not exist yet when this file is included.
!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW AutostartShow
  !define MUI_PAGE_CUSTOMFUNCTION_LEAVE AutostartLeave

  Function AutostartShow
    ; MUI puts its two checkboxes at 90u and 110u, so this is the next row.
    ${NSD_CreateCheckbox} 120u 130u 195u 10u "Start ${PRODUCTNAME} with Windows"
    Pop $AutostartCheckbox
    SetCtlColors $AutostartCheckbox "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
    ${NSD_Check} $AutostartCheckbox
  FunctionEnd

  ; Runs before MUI starts the app from the same page.
  Function AutostartLeave
    ${NSD_GetState} $AutostartCheckbox $AutostartChecked
    ${If} $AutostartChecked = ${BST_CHECKED}
      WriteRegStr HKCU "${AUTOSTART_RUN_KEY}" "${PRODUCTNAME}" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
      ; An old "Disabled" would silently win over the box the user has just ticked.
      DeleteRegValue HKCU "${AUTOSTART_APPROVED_KEY}" "${PRODUCTNAME}"
    ${Else}
      DeleteRegValue HKCU "${AUTOSTART_RUN_KEY}" "${PRODUCTNAME}"
    ${EndIf}
  FunctionEnd
!macroend
