Unicode true
RequestExecutionLevel user
!include "MUI2.nsh"
!include "x64.nsh"
Name "EverEngine"
OutFile "..\dist\EverEngine-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\EverEngine"
SetCompressor /SOLID lzma
BrandingText "EverEngine   /   Windows x64"
!define APPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\EverEngine"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define MUI_ICON "..\target\setup.ico"
!define MUI_UNICON "..\target\setup.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "..\target\welcome.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "..\target\welcome.bmp"
!define MUI_WELCOMEPAGE_TITLE "Установка EverEngine"
!define MUI_WELCOMEPAGE_TEXT "Живые обои для Windows.$\r$\n$\r$\nПрограмма установится только для вашего пользователя в $INSTDIR.$\r$\n$\r$\nПеред обновлением закройте EverEngine через значок в трее. Библиотека и настройки сохранятся.$\r$\n$\r$\nПосле первого запуска EverEngine будет открываться в трее при входе в Windows. Это можно отключить в общих настройках."
!define MUI_FINISHPAGE_RUN "$INSTDIR\EverEngine.exe"
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Создать ярлык на рабочем столе"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION desktopShortcut
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK "Для EverEngine нужна 64-разрядная версия Windows."
    Abort
  ${EndIf}
FunctionEnd
Function desktopShortcut
  CreateShortcut "$DESKTOP\EverEngine.lnk" "$INSTDIR\EverEngine.exe"
  WriteRegDWORD HKCU "${APPKEY}" "DesktopShortcut" 1
FunctionEnd
Section
  SetOutPath "$INSTDIR"
  !include "..\target\install-files.nsh"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\EverEngine.lnk" "$INSTDIR\EverEngine.exe"
  WriteRegStr HKCU "${APPKEY}" "DisplayName" "EverEngine"
  WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${APPKEY}" "DisplayIcon" "$INSTDIR\EverEngine.exe"
  WriteRegStr HKCU "${APPKEY}" "Publisher" "e3vver"
  WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${APPKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
SectionEnd
Section "Uninstall"
  ClearErrors
  Delete "$INSTDIR\EverEngine.exe"
  IfErrors 0 +3
    MessageBox MB_OK "Закройте EverEngine через меню в трее и повторите удаление." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "${RUNKEY}" "EverEngine"
  StrCmp $0 '"$INSTDIR\EverEngine.exe" --tray' 0 +2
    DeleteRegValue HKCU "${RUNKEY}" "EverEngine"
  ReadRegDWORD $0 HKCU "${APPKEY}" "DesktopShortcut"
  StrCmp $0 1 0 +2
    Delete "$DESKTOP\EverEngine.lnk"
  Delete "$SMPROGRAMS\EverEngine.lnk"
  DeleteRegKey HKCU "${APPKEY}"
  !include "..\target\remove-files.nsh"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"
SectionEnd
