Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
SetCompressor /SOLID lzma
RequestExecutionLevel user
Name "LiteLink"
BrandingText "LiteLink ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "LiteLink"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "LiteLink 安装程序"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "LiteLink contributors"
!ifdef TESTID
  !define UNKEY "Software\${TESTID}\Uninstall"
  !define RUNKEY "Software\${TESTID}\Run"
  !define MENU "$INSTDIR\Menu.lnk"
  !define DESK "$INSTDIR\Desktop.lnk"
  OutFile "../.tools/${TESTID}.exe"
  InstallDir "$TEMP\${TESTID}"
!else
  !define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\LiteLink"
  !define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"
  !define MENU "$SMPROGRAMS\LiteLink.lnk"
  !define DESK "$DESKTOP\LiteLink.lnk"
  OutFile "../dist/rust/LiteLink-${VERSION}-windows-amd64-setup.exe"
  InstallDir "$LOCALAPPDATA\Programs\LiteLink"
!endif

!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "LiteLink 提供私人组网和浏览器终端。安装范围为当前用户。$\r$\n$\r$\n升级前请在网页的「设置 → 服务」中关闭 LiteLink。安装后可在同一页面开启登录自启。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\litelink.exe"
!define MUI_FINISHPAGE_RUN_TEXT "运行 LiteLink 并打开网页"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "卸载前请在「设置 → 服务」中关闭 LiteLink。卸载会移除本次安装的自启项，保留用户配置、密码和证书。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
FunctionEnd

Section "LiteLink"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File /oname=litelink.exe "../dist/rust/litelink-windows-amd64.exe"
  File "../README.md"
  File "../THIRD_PARTY.txt"
  File "../third_party/WINTUN-LICENSE.txt"
  File "../third_party/GPL-3.txt"
  File /oname=EasyTier-LICENSE.txt "../third_party/EasyTier/LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "${MENU}" "$INSTDIR\litelink.exe"
  CreateShortcut "${DESK}" "$INSTDIR\litelink.exe"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "LiteLink"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\litelink.exe"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext current
  ReadRegStr $0 HKCU "${UNKEY}" "InstallLocation"
  StrCmp $0 "$INSTDIR" 0 mismatch
  retry:
  ClearErrors
  Delete "$INSTDIR\litelink.exe"
  IfErrors 0 clean
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "请先在网页的「设置 → 服务」中关闭 LiteLink，然后重试。" /SD IDCANCEL IDRETRY retry
  mismatch:
  Abort
  clean:
  ReadRegStr $0 HKCU "${RUNKEY}" "LiteLink"
  StrCmp $0 '"$INSTDIR\litelink.exe" background' 0 +2
  DeleteRegValue HKCU "${RUNKEY}" "LiteLink"
  DeleteRegKey HKCU "${UNKEY}"
  Delete "${MENU}"
  Delete "${DESK}"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\THIRD_PARTY.txt"
  Delete "$INSTDIR\WINTUN-LICENSE.txt"
  Delete "$INSTDIR\GPL-3.txt"
  Delete "$INSTDIR\EasyTier-LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
