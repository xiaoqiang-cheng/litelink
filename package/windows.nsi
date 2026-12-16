Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
SetCompressor /SOLID lzma
!ifdef TESTID
  RequestExecutionLevel user
  !define ROOTKEY HKCU
!else
  RequestExecutionLevel admin
  !define ROOTKEY HKLM
!endif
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
  InstallDir "$PROGRAMFILES64\LiteLink"
!endif

!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "LiteLink 提供私人组网和浏览器终端。安装将请求管理员权限，在 Program Files 中安装按需启动的 LiteLinkMesh 网卡服务。Web 入口仍由普通用户运行。$\r$\n$\r$\n升级前请在网页的「设置 → 本机」中关闭 LiteLink。安装后自动打开网页，默认登录自启，可在同一页面关闭。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TEXT "已安装 LiteLink。请在浏览器中完成设置。网页未打开时，请从普通用户的桌面打开 LiteLink。"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "卸载前请在「设置 → 本机」中关闭 LiteLink。卸载会移除本次安装的自启项，保留用户配置、密码和证书。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  !ifndef TESTID
    ; An elevated service must never execute from a caller-selected path.
    StrCpy $INSTDIR "$PROGRAMFILES64\LiteLink"
  !endif
FunctionEnd

Section "LiteLink"
  !ifdef TESTID
    SetShellVarContext current
  !else
    SetShellVarContext all
  !endif
  !ifndef TESTID
    ReadRegStr $0 HKLM "${UNKEY}" "InstallLocation"
    StrCmp $0 "$INSTDIR" 0 fresh
    IfFileExists "$INSTDIR\litelink.exe" 0 fresh
    nsExec::ExecToLog '"$INSTDIR\litelink.exe" remove-adapter'
    Pop $0
    StrCmp $0 0 fresh
    Abort "无法更新网卡服务，请先关闭 LiteLink。"
    fresh:
  !endif
  SetOutPath "$INSTDIR"
  File /oname=litelink.exe "../dist/rust/litelink-windows-amd64.exe"
  File "../README.md"
  File "../THIRD_PARTY.txt"
  File "../third_party/WINTUN-LICENSE.txt"
  File "../third_party/GPL-3.txt"
  File /oname=EasyTier-LICENSE.txt "../third_party/EasyTier/LICENSE"
  !ifndef TESTID
    nsExec::ExecToLog '"$INSTDIR\litelink.exe" install-adapter'
    Pop $0
    StrCmp $0 0 registered
    MessageBox MB_ICONSTOP "无法安装 LiteLinkMesh 网卡服务，请核对系统权限和已有服务。" /SD IDOK
    SetErrorLevel 1
    Abort
    registered:
  !endif
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "${MENU}" "$INSTDIR\litelink.exe" "install"
  CreateShortcut "${DESK}" "$INSTDIR\litelink.exe" "install"
  WriteRegStr ${ROOTKEY} "${UNKEY}" "DisplayName" "LiteLink"
  WriteRegStr ${ROOTKEY} "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr ${ROOTKEY} "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr ${ROOTKEY} "${UNKEY}" "DisplayIcon" "$INSTDIR\litelink.exe"
  WriteRegStr ${ROOTKEY} "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD ${ROOTKEY} "${UNKEY}" "NoModify" 1
  WriteRegDWORD ${ROOTKEY} "${UNKEY}" "NoRepair" 1
  !ifndef TESTID
    ; Hand the shortcut to the logged-in shell. The install action rejects
    ; elevated tokens, including desktops without a filtered user token.
    IfSilent done
    Exec '"$WINDIR\explorer.exe" "${MENU}"'
    done:
  !endif
SectionEnd

Section "Uninstall"
  SetRegView 64
  !ifdef TESTID
    SetShellVarContext current
  !else
    SetShellVarContext all
  !endif
  ReadRegStr $0 ${ROOTKEY} "${UNKEY}" "InstallLocation"
  StrCmp $0 "$INSTDIR" 0 mismatch
  !ifndef TESTID
    StrCmp "$INSTDIR" "$PROGRAMFILES64\LiteLink" 0 mismatch
    IfFileExists "$INSTDIR\litelink.exe" 0 retry
    nsExec::ExecToLog '"$INSTDIR\litelink.exe" remove-adapter'
    Pop $0
    StrCmp $0 0 retry
    Abort "无法移除网卡服务。"
  !endif
  retry:
  ClearErrors
  Delete "$INSTDIR\litelink.exe"
  IfErrors 0 clean
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "请先在网页的「设置 → 本机」中关闭 LiteLink，然后重试。" /SD IDCANCEL IDRETRY retry
  mismatch:
  Abort
  clean:
  ReadRegStr $0 HKCU "${RUNKEY}" "LiteLink"
  StrCmp $0 '"$INSTDIR\litelink.exe" background' 0 +2
  DeleteRegValue HKCU "${RUNKEY}" "LiteLink"
  DeleteRegKey ${ROOTKEY} "${UNKEY}"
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
