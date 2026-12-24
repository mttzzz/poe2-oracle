; PoE2 Oracle installer (NSIS 3, built by packaging/build-release.ps1 with the official NSIS 3.12
; zip). Per-user, no admin rights: installs to %LOCALAPPDATA%\Programs\PoE2 Oracle, lists itself in
; Windows' "Installed apps", adds a Start menu shortcut and, when asked, the same autostart entry the
; app's settings write.
;
;   makensis /INPUTCHARSET UTF8 /DVERSION=0.1.0 packaging\installer.nsi
;
; Optional defines, paths relative to this file: APP_EXE_PATH (default
; ..\target\release\poe2-oracle.exe) and OUT_DIR (default ..\target\dist, must exist and hold the
; THIRD-PARTY-NOTICES.html build-release.ps1 writes there first). The output is
; ${OUT_DIR}\PoE2-Oracle-Setup-${VERSION}.exe -- the asset name crates/auto-update looks for.
;
; A release signed outside makensis (through SignPath: .github/workflows/release.yml) must sign the
; uninstaller before the installer carries it, so it is built in two passes, as in the NSIS wiki's
; "Signing an Uninstaller externally" (build-release.ps1 -Stage runs them): with EXPORT_UNINST=<file>
; makensis also writes the uninstaller it generated to <file>; with IMPORT_UNINST=<file> the
; installer carries <file>, that uninstaller signed, and generates none. Absolute paths; one of the
; two at most.
;
; Command line:
;   /S          silent (NSIS built-in): no UI, the autostart entry and the automatic-updates choice
;               are left exactly as they were
;   /relaunch   with /S: start PoE2 Oracle once done -- the new copy, or the old one if installing
;               failed. crates/auto-update starts updates as `/S /relaunch`, then quits the app.
;   /D=<dir>    install directory (NSIS built-in, must come last)
;
; The uninstaller removes the program with its license files, the shortcut, the autostart entry,
; the "Installed apps" entry and the saved pathofexile.com sign-in; settings and caches only when
; the user ticks "Settings and cache" (never in /S mode). Before it removes anything it has the app
; tell oracle.pushka.biz that the install is gone (the app's --uninstalled, which says nothing
; unless Send anonymous statistics is on): for 8 s at most, and whatever happens the uninstall goes
; on.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
; A file still locked by a lingering process must fail the install (and, for /relaunch, restart the
; old copy) instead of being skipped: skipping would report success with the old exe in place.
AllowSkipFiles off

!ifndef VERSION
  !error "Pass the app version: makensis /DVERSION=x.y.z installer.nsi"
!endif
!define /ifndef APP_EXE_PATH "..\target\release\poe2-oracle.exe"
!define /ifndef OUT_DIR "..\target\dist"
!ifdef EXPORT_UNINST & IMPORT_UNINST
  !error "EXPORT_UNINST and IMPORT_UNINST are the two passes of a signed build: define one of them"
!endif
!ifdef EXPORT_UNINST
  ; %1 is the uninstaller makensis just generated, in a temporary file; a copy of it leaves what the
  ; installer then packs as it was. cp for a makensis built for Linux.
  !ifdef NSIS_WIN32_MAKENSIS
    !uninstfinalize 'copy /Y "%1" "${EXPORT_UNINST}"' = 0
  !else
    !uninstfinalize 'cp "%1" "${EXPORT_UNINST}"' = 0
  !endif
!endif

!define PRODUCT_NAME "PoE2 Oracle"
; The publisher in "Installed apps" and the CompanyName of the installer and the uninstaller: the
; project's name, as on the exe (crates/poe2-oracle/build.rs). The publisher Windows names when it
; checks a signed file is the certificate's subject instead; with SignPath's, "SignPath Foundation".
!define PUBLISHER "${PRODUCT_NAME}"
; The copyright holder, as in LICENSE-MIT.
!define COPYRIGHT "Copyright (c) 2026 mttzzz"
!define APP_EXE "poe2-oracle.exe"
!define UNINSTALLER "uninstall.exe"
; Beside the exe: the app's two license texts (the repository's LICENSE-MIT and LICENSE-APACHE,
; named .txt so a double-click opens them) and the third-party notices.
!define LICENSE_MIT "LICENSE-MIT.txt"
!define LICENSE_APACHE "LICENSE-APACHE.txt"
!define NOTICES "THIRD-PARTY-NOTICES.html"
!define ICON "..\crates\poe2-oracle\assets\icon\poe2-oracle.ico"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}"
; The autostart entry, exactly as the app's settings write it (agreed with the settings module
; 2026-09-22): HKCU Run value "PoE2 Oracle" = "<exe>" --autostart. Task Manager's "Disable" does
; not touch Run but writes a same-named value under StartupApproved\Run; enabling clears that value,
; as the app does, so that enabling here actually takes effect.
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define STARTUP_APPROVED_KEY "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
!define RUN_VALUE "${PRODUCT_NAME}"
; The running app's hidden door window (crates/poe2-oracle/src/platform/instance.rs): WM_CLOSE to
; it quits the app the normal way.
!define DOOR_CLASS "PoE2Oracle.Instance"
; directories::ProjectDirs::from("", "", "poe2-oracle"): settings under %APPDATA%\poe2-oracle,
; caches (prices, catalogs, downloaded updates) under %LOCALAPPDATA%\poe2-oracle.
!define DATA_DIR "poe2-oracle"
; The choices of Update automatically and Send anonymous statistics the privacy page leaves for the
; app's first start (crates/poe2-oracle/src/paths.rs, update_choice_file and
; statistics_choice_file): `on` or `off`, no newline, a file each. The app applies each once, right
; after it has loaded its settings, and deletes the file. Only an interactive run writes them.
!define UPDATE_CHOICE_DIR "$LOCALAPPDATA\${DATA_DIR}\data"
!define UPDATE_CHOICE_FILE "${UPDATE_CHOICE_DIR}\update-choice"
!define STATISTICS_CHOICE_FILE "${UPDATE_CHOICE_DIR}\statistics-choice"
; The saved settings (crates/poe2-oracle/src/paths.rs, settings_file), where the boxes' presets look
; for what the player chose in the app.
!define SETTINGS_FILE "$APPDATA\${DATA_DIR}\config\settings.json"
; The player's pathofexile.com session: a generic Windows credential under this target name
; (crates/poe2-oracle/src/session.rs, CREDENTIAL_TARGET). It is a key to their web account, not a
; setting, so every uninstall deletes it, "Settings and cache" ticked or not.
!define CREDENTIAL_TARGET "PoE2 Oracle/pathofexile.com"
; CredDeleteW's type for a generic credential (wincred.h).
!define CRED_TYPE_GENERIC 1
; RegGetValueW's arguments (winreg.h), for the StartupApproved value: binary, which NSIS's own
; registry instructions don't read.
!define /ifndef HKEY_CURRENT_USER 0x80000001
!define RRF_RT_REG_BINARY 0x00000008

; VIProductVersion takes four numbers: cut a pre-release suffix ("0.2.0-rc.1" -> "0.2.0").
!searchparse "${VERSION}-" "" VERSION_CORE "-"

Name "${PRODUCT_NAME}"
OutFile "${OUT_DIR}\PoE2-Oracle-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT_NAME}"
; Reinstalls and updates go wherever the previous install went.
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
BrandingText "${PRODUCT_NAME} ${VERSION}"

; The installer's version information, which makensis gives the uninstaller too. ProductName and
; ProductVersion are what SignPath checks before it signs either (packaging/signpath): the project's
; name and the full version, as on the exe.
VIProductVersion "${VERSION_CORE}.0"
VIFileVersion "${VERSION_CORE}.0"
VIAddVersionKey /LANG=0 "ProductName" "${PRODUCT_NAME}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileDescription" "${PRODUCT_NAME} Setup"
VIAddVersionKey /LANG=0 "CompanyName" "${PUBLISHER}"
VIAddVersionKey /LANG=0 "LegalCopyright" "${COPYRIGHT}"

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "WinMessages.nsh"
!include "StrFunc.nsh"
; StrFunc.nsh wants each function declared once, at the top level, before any function uses it.
${Using:StrFunc} StrStr

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING

; First what the app sends over the internet, with a link to the privacy policy: SignPath
; Foundation's terms ask software that sends data to services the user didn't name to show its
; privacy policy while installing, and to offer an installation option that turns those functions
; off. There are two: Update automatically (the app stays connected to oracle.pushka.biz, which
; counts starts, installs and updates) and Send anonymous statistics (the app tells it numbers of
; its use, under a random id of the installation), so their boxes are on this page too: their
; choices are left for the app's first start (UPDATE_CHOICE_FILE, STATISTICS_CHOICE_FILE) by the
; install section. A silent run (/S: the app's updates, winget) shows no page and leaves the
; choices as they were.
Page custom PrivacyPage PrivacyPageLeave

; Leaving the folder page closes a running copy, before anything is installed: Cancel in its
; question keeps the player on the page instead of ending the installation.
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE DirectoryLeave
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
; The Finish page's first checkbox starts the app with --installed: its settings window opens with
; the welcome over it (crates/poe2-oracle/src/launch.rs), the player's sign that the install
; worked. The second one is the autostart choice: preset from the registry when the page shows,
; applied when the user clicks Finish -- before the app starts, since the welcome says whether it
; starts with Windows (FinishPageLeave). A silent run never reaches this page, which is what keeps
; /S updates from changing autostart, and their restarts (.onInstSuccess, .onInstFailed) from
; bringing up the welcome.
!define MUI_FINISHPAGE_NOREBOOTSUPPORT
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_PARAMETERS "--installed"
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(AutostartOption)"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION AutostartBoxAction
!define MUI_PAGE_CUSTOMFUNCTION_SHOW FinishPageShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE FinishPageLeave
!insertmacro MUI_PAGE_FINISH

; The uninstaller's pages, sections and functions go only where makensis generates it: an
; IMPORT_UNINST build carries it ready-made.
!ifndef IMPORT_UNINST
  !insertmacro MUI_UNPAGE_COMPONENTS
  !insertmacro MUI_UNPAGE_INSTFILES
!endif

; The first language is the fallback for any Windows display language other than these two.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

LangString AutostartOption ${LANG_ENGLISH} "Start with Windows"
LangString AutostartOption ${LANG_RUSSIAN} "Запускать вместе с Windows"
LangString AppRunning ${LANG_ENGLISH} "PoE2 Oracle is running and will be closed to continue."
LangString AppRunning ${LANG_RUSSIAN} "PoE2 Oracle запущен и будет закрыт, чтобы продолжить."
LangString AppNotClosed ${LANG_ENGLISH} "PoE2 Oracle could not be closed. Quit it yourself: Quit in its tray icon's menu, Close window in its taskbar button's right-click menu, or Settings → Help → Quit the app. Then click Retry."
LangString AppNotClosed ${LANG_RUSSIAN} "Не удалось закрыть PoE2 Oracle. Закройте его сами: «Выход» в меню значка в трее, «Закрыть окно» в меню кнопки на панели задач (правой кнопкой) или «Настройки» → «Помощь» → «Выйти из программы». Затем нажмите «Повторить»."
LangString ClosingApp ${LANG_ENGLISH} "Closing PoE2 Oracle..."
LangString ClosingApp ${LANG_RUSSIAN} "Закрываю PoE2 Oracle..."
LangString ProgramDescription ${LANG_ENGLISH} "The program, its Start menu shortcut, its autostart entry and the saved pathofexile.com sign-in."
LangString ProgramDescription ${LANG_RUSSIAN} "Программа, её ярлык в меню «Пуск», автозапуск и сохранённый вход на pathofexile.com."
LangString SettingsSection ${LANG_ENGLISH} "Settings and cache"
LangString SettingsSection ${LANG_RUSSIAN} "Настройки и кэш"
LangString SettingsDescription ${LANG_ENGLISH} "Also delete your settings and the downloaded price data. Leave unticked to keep them for a reinstall."
LangString SettingsDescription ${LANG_RUSSIAN} "Удалить также настройки и загруженные данные о ценах. Оставьте без отметки, чтобы сохранить их для переустановки."
LangString PrivacyTitle ${LANG_ENGLISH} "Privacy"
LangString PrivacyTitle ${LANG_RUSSIAN} "Конфиденциальность"
LangString PrivacySubtitle ${LANG_ENGLISH} "What PoE2 Oracle sends over the internet."
LangString PrivacySubtitle ${LANG_RUSSIAN} "Что PoE2 Oracle отправляет через интернет."
LangString PrivacyText ${LANG_ENGLISH} "PoE2 Oracle collects no personal data. Prices and pictures come from the Path of Exile trade site, GGG's server and poe2scout, updates and gem prices from oracle.pushka.biz, which sees your IP address and app version.$\r$\n$\r$\nWith statistics on, the app also sends oracle.pushka.biz, under a random id of this installation, only numbers: the minutes it ran while Path of Exile 2 was running, price checks, which features you use, and the uninstall. No items, prices or texts. Untick either box below, or turn them off later in the settings (General). Reports go only when you send them."
LangString PrivacyText ${LANG_RUSSIAN} "PoE2 Oracle не собирает личных данных. Цены и картинки он берёт с сайта торговли Path of Exile, сервера GGG и poe2scout, обновления и цены камней — с oracle.pushka.biz: он видит ваш IP-адрес и версию программы.$\r$\n$\r$\nС включённой статистикой программа шлёт туда же только числа под случайным номером установки: минуты работы при запущенной Path of Exile 2, число проверок цен, используемые функции и удаление программы. Ни предметов, ни цен, ни текстов. Любую отметку можно снять сейчас или позже в настройках («Общие»). Отчёты уходят только по вашей кнопке."
LangString PrivacyLink ${LANG_ENGLISH} "Privacy policy: oracle.pushka.biz/guide/en/privacy.html"
LangString PrivacyLink ${LANG_RUSSIAN} "Политика конфиденциальности: oracle.pushka.biz/guide/ru/privacy.html"
LangString PrivacyUrl ${LANG_ENGLISH} "https://oracle.pushka.biz/guide/en/privacy.html"
LangString PrivacyUrl ${LANG_RUSSIAN} "https://oracle.pushka.biz/guide/ru/privacy.html"
LangString UpdatesOption ${LANG_ENGLISH} "Update automatically"
LangString UpdatesOption ${LANG_RUSSIAN} "Обновлять автоматически"
LangString StatisticsOption ${LANG_ENGLISH} "Send anonymous statistics"
LangString StatisticsOption ${LANG_RUSSIAN} "Отправлять анонимную статистику"

; Sets _RESULT to 0 when this user runs a PoE2 Oracle process: `find` exits 0 when tasklist listed
; one. Every tool by full path, since a Unix `find` earlier on PATH (Git's usr\bin) would answer
; differently; the outer quotes are the ones cmd /c strips. electron-builder's per-user NSIS
; template detects running apps the same way.
!macro FIND_RUNNING_APP _RESULT
  nsExec::Exec `"$SYSDIR\cmd.exe" /c ""$SYSDIR\tasklist.exe" /FI "USERNAME eq %USERNAME%" /FI "IMAGENAME eq ${APP_EXE}" /FO CSV /NH | "$SYSDIR\find.exe" /I "${APP_EXE}""`
  Pop ${_RESULT}
!macroend

; Closes this user's running PoE2 Oracle, which keeps its exe locked -- an interactive run asks
; first. Politely first: WM_CLOSE to the app's door window (crates/poe2-oracle/src/platform/
; instance.rs) quits it the normal way, tray icon removed, and an updating app is quitting on its
; own already (crates/auto-update starts the installer, then the app exits); either gets 10 s.
; Then force-closing: gpui leaves its message loop on no window message (gpui_windows events.rs
; at the pinned rev), so a copy without the door -- or one that doesn't go -- is killed, which
; leaves its tray icon behind until the mouse passes over it.
; Cancel in either question aborts: called from the folder page's leave function, that keeps the
; player on the page; from a section, it ends the (un)installation.
!macro CLOSE_RUNNING_APP_FUNCTION PREFIX
  Function ${PREFIX}CloseRunningApp
    Push $R0
    Push $R1
    !insertmacro FIND_RUNNING_APP $R0
    ${If} $R0 == 0
    ${AndIfNot} ${Silent}
      MessageBox MB_OKCANCEL|MB_ICONINFORMATION "$(AppRunning)" IDOK close_app
      Pop $R1
      Pop $R0
      Abort
    ${EndIf}
    close_app:
    ${If} $R0 == 0
      DetailPrint "$(ClosingApp)"
      FindWindow $R1 "${DOOR_CLASS}"
      ${If} $R1 <> 0
        SendMessage $R1 ${WM_CLOSE} 0 0 /TIMEOUT=2000
      ${EndIf}
      ${If} $R1 <> 0
      ${OrIf} ${Silent}
        StrCpy $R1 0
        ${Do}
          Sleep 250
          !insertmacro FIND_RUNNING_APP $R0
          ${If} $R0 != 0
            ${ExitDo}
          ${EndIf}
          IntOp $R1 $R1 + 1
        ${LoopUntil} $R1 >= 40
      ${EndIf}
    ${EndIf}
    ${If} $R0 == 0
      StrCpy $R1 0
      ${Do}
        nsExec::Exec `"$SYSDIR\cmd.exe" /c ""$SYSDIR\taskkill.exe" /F /FI "USERNAME eq %USERNAME%" /IM "${APP_EXE}""`
        Pop $R0
        Sleep 500
        !insertmacro FIND_RUNNING_APP $R0
        ${If} $R0 != 0
          ${ExitDo}
        ${EndIf}
        IntOp $R1 $R1 + 1
        ${If} $R1 >= 6
          MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(AppNotClosed)" /SD IDCANCEL IDRETRY retry_close
          Pop $R1
          Pop $R0
          Abort
          retry_close:
          StrCpy $R1 0
        ${EndIf}
      ${Loop}
    ${EndIf}
    ; A process that just left the process list can hold its exe a moment longer.
    ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
      StrCpy $R1 0
      ${Do}
        ClearErrors
        FileOpen $R0 "$INSTDIR\${APP_EXE}" a
        ${IfNot} ${Errors}
          FileClose $R0
          ${ExitDo}
        ${EndIf}
        Sleep 250
        IntOp $R1 $R1 + 1
      ${LoopUntil} $R1 >= 40
    ${EndIf}
    Pop $R1
    Pop $R0
  FunctionEnd
!macroend
!insertmacro CLOSE_RUNNING_APP_FUNCTION ""
!ifndef IMPORT_UNINST
  !insertmacro CLOSE_RUNNING_APP_FUNCTION "un."
!endif

Var Relaunch
; The privacy page's Update automatically and Send anonymous statistics boxes, and their choices,
; "on" or "off": empty until the page first shows, so they stay empty in a silent run, which shows
; no page.
Var UpdatesBox
Var UpdateChoice
Var StatisticsBox
Var StatisticsChoice

Function .onInit
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/relaunch" $R1
  ${IfNot} ${Errors}
  ${AndIf} ${Silent}
    StrCpy $Relaunch 1
  ${EndIf}
FunctionEnd

Section "-${PRODUCT_NAME}"
  SetOutPath "$INSTDIR"
  ; What a silent run (an update) closes the app with; an interactive one closed it already on
  ; leaving the folder page, and asks again only if it was started since.
  Call CloseRunningApp
  File "/oname=${APP_EXE}" "${APP_EXE_PATH}"
  File "/oname=${LICENSE_MIT}" "..\LICENSE-MIT"
  File "/oname=${LICENSE_APACHE}" "..\LICENSE-APACHE"
  File "${OUT_DIR}\${NOTICES}"
  !ifdef IMPORT_UNINST
    File "/oname=${UNINSTALLER}" "${IMPORT_UNINST}"
  !else
    WriteUninstaller "$INSTDIR\${UNINSTALLER}"
  !endif
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}.lnk" "$INSTDIR\${APP_EXE}"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "https://oracle.pushka.biz/"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "HelpLink" "https://oracle.pushka.biz/"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $R0 $R1 $R2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $R0
  ; The privacy page's choices of Update automatically and Send anonymous statistics, for the
  ; app's first start: written here and not on leaving the page, so that a cancelled installation
  ; leaves nothing behind. Not in a silent run, which shows no page and leaves the player's
  ; choices as they were.
  ${If} $UpdateChoice != ""
    CreateDirectory "${UPDATE_CHOICE_DIR}"
    ClearErrors
    FileOpen $R0 "${UPDATE_CHOICE_FILE}" w
    ${IfNot} ${Errors}
      FileWrite $R0 $UpdateChoice
      FileClose $R0
    ${EndIf}
  ${EndIf}
  ${If} $StatisticsChoice != ""
    CreateDirectory "${UPDATE_CHOICE_DIR}"
    ClearErrors
    FileOpen $R0 "${STATISTICS_CHOICE_FILE}" w
    ${IfNot} ${Errors}
      FileWrite $R0 $StatisticsChoice
      FileClose $R0
    ${EndIf}
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ${If} $Relaunch == 1
    Exec '"$INSTDIR\${APP_EXE}"'
  ${EndIf}
FunctionEnd

Function .onInstFailed
  ; Files are replaced only after the old copy closed, so whatever exe is in place still runs:
  ; an update that failed must not leave the player without the app -- unless the old copy never
  ; closed (the reason it failed), in which case the player still has it.
  ${If} $Relaunch == 1
  ${AndIf} ${FileExists} "$INSTDIR\${APP_EXE}"
    !insertmacro FIND_RUNNING_APP $R0
    ${If} $R0 != 0
      Exec '"$INSTDIR\${APP_EXE}"'
    ${EndIf}
  ${EndIf}
FunctionEnd

; The privacy page: what the app sends, the link to the policy, and the Update automatically and
; Send anonymous statistics boxes below them. The boxes are preset when the page first shows and
; keep what the player set after that (Back from the folder page and forward again). The text's
; label is tall enough for its Russian version, the longer one -- the page is full: the link and
; the two boxes come under it, each as high as its line.
Function PrivacyPage
  !insertmacro MUI_HEADER_TEXT "$(PrivacyTitle)" "$(PrivacySubtitle)"
  nsDialogs::Create 1018
  Pop $R0
  ${If} $R0 == error
    Abort
  ${EndIf}
  ${NSD_CreateLabel} 0u 0u 100% 88u "$(PrivacyText)"
  Pop $R0
  ${NSD_CreateLink} 0u 90u 100% 10u "$(PrivacyLink)"
  Pop $R0
  ${NSD_OnClick} $R0 OpenPrivacyPolicy
  ${NSD_CreateCheckBox} 0u 103u 100% 11u "$(UpdatesOption)"
  Pop $UpdatesBox
  ${NSD_CreateCheckBox} 0u 116u 100% 11u "$(StatisticsOption)"
  Pop $StatisticsBox
  ${If} $UpdateChoice == ""
    Call PresetChoices
  ${EndIf}
  ${If} $UpdateChoice == "on"
    ${NSD_Check} $UpdatesBox
  ${EndIf}
  ${If} $StatisticsChoice == "on"
    ${NSD_Check} $StatisticsBox
  ${EndIf}
  nsDialogs::Show
FunctionEnd

; Sets the choices from the saved settings, when the privacy page first shows. Update automatically
; is off exactly when a line of settings.json holds `"check_updates": false` -- how the app's
; pretty-printed JSON spells it -- and on otherwise, with no settings yet too. Send anonymous
; statistics is off exactly when a line holds `"statistics": false`, on when one holds
; `"statistics": true`, and, in a file from before the setting, as Update automatically is: the app
; reads such a file the same way (crates/poe2-oracle/src/settings.rs, SETTINGS_VERSION 4), so a
; player who turned updates off doesn't start sending by reinstalling. A reinstall keeps what the
; player chose in the app, and both boxes are on by default.
Function PresetChoices
  Push $R0
  Push $R1
  Push $R2
  StrCpy $UpdateChoice "on"
  StrCpy $StatisticsChoice ""
  ClearErrors
  FileOpen $R0 "${SETTINGS_FILE}" r
  ${IfNot} ${Errors}
    ${Do}
      ClearErrors
      FileRead $R0 $R1
      ${If} ${Errors}
        ${ExitDo}
      ${EndIf}
      ${StrStr} $R2 $R1 '"check_updates": false'
      ${If} $R2 != ""
        StrCpy $UpdateChoice "off"
      ${EndIf}
      ${StrStr} $R2 $R1 '"statistics": false'
      ${If} $R2 != ""
        StrCpy $StatisticsChoice "off"
      ${EndIf}
      ${StrStr} $R2 $R1 '"statistics": true'
      ${If} $R2 != ""
        StrCpy $StatisticsChoice "on"
      ${EndIf}
    ${Loop}
    FileClose $R0
  ${EndIf}
  ${If} $StatisticsChoice == ""
    StrCpy $StatisticsChoice $UpdateChoice
  ${EndIf}
  Pop $R2
  Pop $R1
  Pop $R0
FunctionEnd

; Leaving the privacy page forward: the boxes, as the player left them, are the choices.
Function PrivacyPageLeave
  ${NSD_GetState} $UpdatesBox $R0
  ${If} $R0 == ${BST_CHECKED}
    StrCpy $UpdateChoice "on"
  ${Else}
    StrCpy $UpdateChoice "off"
  ${EndIf}
  ${NSD_GetState} $StatisticsBox $R0
  ${If} $R0 == ${BST_CHECKED}
    StrCpy $StatisticsChoice "on"
  ${Else}
    StrCpy $StatisticsChoice "off"
  ${EndIf}
FunctionEnd

; The privacy page's link, clicked: its handle comes on the stack.
Function OpenPrivacyPolicy
  Pop $R0
  ExecShell "open" "$(PrivacyUrl)"
FunctionEnd

Function DirectoryLeave
  Call CloseRunningApp
FunctionEnd

; Ticks the autostart box exactly when "Start with Windows" is on for this install, as the app's
; settings read it (crates/poe2-oracle/src/platform/autostart.rs): the Run value starts this
; folder's exe, and Task Manager hasn't disabled it. So Finish keeps the player's choice as it is:
; a first install doesn't start with Windows unless the player ticks the box, and a reinstall
; brings back no autostart the player turned off, in the app or in Task Manager. A Run value
; another copy left elsewhere counts as off, as in the app: Finish removes it, or points it here
; if the box is ticked.
Function FinishPageShow
  ReadRegStr $R0 HKCU "${RUN_KEY}" "${RUN_VALUE}"
  ${If} $R0 == '"$INSTDIR\${APP_EXE}" --autostart'
    ; Task Manager's switch: the low bit of the StartupApproved value's first byte; no value,
    ; or one that can't be read, leaves the entry enabled.
    System::Alloc 64
    Pop $R1
    System::Call 'advapi32::RegGetValueW(p ${HKEY_CURRENT_USER}, w "${STARTUP_APPROVED_KEY}", w "${RUN_VALUE}", i ${RRF_RT_REG_BINARY}, p 0, p R1, *i 64) i .R2'
    StrCpy $R3 0
    ${If} $R2 == 0
      System::Call '*$R1(&i1 .R3)'
      IntOp $R3 $R3 & 1
    ${EndIf}
    System::Free $R1
    ${If} $R3 == 0
      ${NSD_Check} $mui.FinishPage.ShowReadme
    ${EndIf}
  ${EndIf}
FunctionEnd

; Runs before the Finish page's own actions -- before its Run box starts the app, whose welcome
; says whether it starts with Windows: the autostart box's choice applies here, both ways, as the
; app's settings apply it. Ticked, the Run value starts this folder's exe, and a Task Manager
; "Disable" is cleared so that it really does; unticked, both values go.
Function FinishPageLeave
  ${NSD_GetState} $mui.FinishPage.ShowReadme $R0
  ${If} $R0 == ${BST_CHECKED}
    WriteRegStr HKCU "${RUN_KEY}" "${RUN_VALUE}" '"$INSTDIR\${APP_EXE}" --autostart'
  ${Else}
    DeleteRegValue HKCU "${RUN_KEY}" "${RUN_VALUE}"
  ${EndIf}
  DeleteRegValue HKCU "${STARTUP_APPROVED_KEY}" "${RUN_VALUE}"
FunctionEnd

; The autostart box's own action, which the page runs after starting the app: none is left, since
; FinishPageLeave applied the choice. MUI needs a function here all the same: without one, a
; ticked box would open the page's readme file, and there is none.
Function AutostartBoxAction
FunctionEnd

!ifndef IMPORT_UNINST
Section "un.${PRODUCT_NAME}" UninstallProgram
  SectionIn RO
  Call un.CloseRunningApp
  ; Tells the service the install is gone, while the exe is still here: the app says nothing unless
  ; Send anonymous statistics is on and the install has its id (crates/poe2-oracle/src/
  ; usage_sync.rs, uninstalled), and gives up on its own after 5 s. nsExec ends it after 8 s at
  ; most; the answer is dropped, and the uninstall goes on whatever the app did.
  ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
    nsExec::Exec /TIMEOUT=8000 '"$INSTDIR\${APP_EXE}" --uninstalled'
    Pop $R0
  ${EndIf}
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${LICENSE_MIT}"
  Delete "$INSTDIR\${LICENSE_APACHE}"
  Delete "$INSTDIR\${NOTICES}"
  Delete "$INSTDIR\${UNINSTALLER}"
  ; Not /r: the user may have chosen a folder that holds other files.
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}.lnk"
  DeleteRegValue HKCU "${RUN_KEY}" "${RUN_VALUE}"
  DeleteRegValue HKCU "${STARTUP_APPROVED_KEY}" "${RUN_VALUE}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  ; No credential (never signed in, or signed out) is already the wanted end: the result is ignored.
  System::Call 'advapi32::CredDeleteW(w "${CREDENTIAL_TARGET}", i ${CRED_TYPE_GENERIC}, i 0)'
SectionEnd

Section /o "un.$(SettingsSection)" UninstallSettings
  RMDir /r "$APPDATA\${DATA_DIR}"
  RMDir /r "$LOCALAPPDATA\${DATA_DIR}"
SectionEnd

!insertmacro MUI_UNFUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${UninstallProgram} "$(ProgramDescription)"
  !insertmacro MUI_DESCRIPTION_TEXT ${UninstallSettings} "$(SettingsDescription)"
!insertmacro MUI_UNFUNCTION_DESCRIPTION_END
!endif
