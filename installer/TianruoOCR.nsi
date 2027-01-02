Unicode true
Name "TianruoOCR"

!ifndef AppVersion
  !define AppVersion "0.1.1"
!endif
!ifndef StageDir
  !define StageDir "..\target\windows-release"
!endif
!ifndef OutputExe
  !define OutputExe "..\target\installer\TianruoOCR-v${AppVersion}-win-x64-setup.exe"
!endif
!define IconFile "..\apps\desktop\assets\icon\tianruo-ocr.ico"
!define ShortcutName "天若 OCR.lnk"
!define UninstallShortcutName "卸载天若 OCR.lnk"
!define LegacyShortcutName "澶╄嫢 OCR.lnk"
!define LegacyUninstallShortcutName "鍗歌浇澶╄嫢 OCR.lnk"

OutFile "${OutputExe}"
InstallDir "$LOCALAPPDATA\Programs\TianruoOCR"
RequestExecutionLevel user
ShowInstDetails show
ShowUnInstDetails show

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "Sections.nsh"
!define MUI_ABORTWARNING
!define MUI_ICON "${IconFile}"
!define MUI_UNICON "${IconFile}"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\tianruo-desktop.exe"
!define MUI_FINISHPAGE_RUN_TEXT "运行天若 OCR"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

VIProductVersion "${AppVersion}.0"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductName" "天若 OCR"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductVersion" "${AppVersion}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "FileDescription" "天若 OCR Windows x64 安装程序"

Section "主程序" SEC_MAIN
  SectionIn RO
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File /r "${StageDir}\*.*"
  File "/oname=tianruo-ocr.ico" "${IconFile}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "DisplayName" "天若 OCR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "DisplayVersion" "${AppVersion}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "DisplayIcon" "$INSTDIR\tianruo-ocr.ico"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "NoRepair" 1

  ; 清理旧版本放在 TianruoOCR 子目录里的开始菜单快捷方式，避免升级后出现重复入口。
  Delete "$SMPROGRAMS\TianruoOCR\${ShortcutName}"
  Delete "$SMPROGRAMS\TianruoOCR\${UninstallShortcutName}"
  Delete "$SMPROGRAMS\TianruoOCR\${LegacyShortcutName}"
  Delete "$SMPROGRAMS\TianruoOCR\${LegacyUninstallShortcutName}"
  RMDir "$SMPROGRAMS\TianruoOCR"

  CreateShortcut "$SMPROGRAMS\${ShortcutName}" "$INSTDIR\tianruo-desktop.exe" "" "$INSTDIR\tianruo-ocr.ico" 0
  CreateShortcut "$SMPROGRAMS\${UninstallShortcutName}" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0
  ${If} ${FileExists} "$SMPROGRAMS\${ShortcutName}"
    DetailPrint "已创建开始菜单快捷方式：$SMPROGRAMS\${ShortcutName}"
  ${Else}
    DetailPrint "警告：开始菜单快捷方式创建失败：$SMPROGRAMS\${ShortcutName}"
    IfSilent start_menu_shortcut_done
      MessageBox MB_ICONEXCLAMATION "开始菜单快捷方式创建失败，可在安装目录中手动运行 tianruo-desktop.exe。"
  start_menu_shortcut_done:
  ${EndIf}
SectionEnd

Section "创建桌面快捷方式" SEC_DESKTOP
  SetShellVarContext current
  CreateShortcut "$DESKTOP\${ShortcutName}" "$INSTDIR\tianruo-desktop.exe" "" "$INSTDIR\tianruo-ocr.ico" 0
  ${If} ${FileExists} "$DESKTOP\${ShortcutName}"
    DetailPrint "已创建桌面快捷方式：$DESKTOP\${ShortcutName}"
  ${Else}
    DetailPrint "警告：桌面快捷方式创建失败：$DESKTOP\${ShortcutName}"
    IfSilent desktop_shortcut_done
      MessageBox MB_ICONEXCLAMATION "桌面快捷方式创建失败，可从开始菜单启动天若 OCR。"
  desktop_shortcut_done:
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_MAIN} "安装天若 OCR 主程序、运行库、模型与开始菜单快捷方式。"
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_DESKTOP} "在当前用户桌面创建“天若 OCR”快捷方式，取消勾选则只保留开始菜单入口。"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  SetShellVarContext current
  ; 升级时仅在桌面快捷方式原本存在的情况下保留创建；用户手动删除后，静默升级不再强制重建。
  ${If} ${FileExists} "$INSTDIR\Uninstall.exe"
    ${IfNot} ${FileExists} "$DESKTOP\${ShortcutName}"
      !insertmacro UnselectSection ${SEC_DESKTOP}
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$DESKTOP\${ShortcutName}"
  Delete "$SMPROGRAMS\${ShortcutName}"
  Delete "$SMPROGRAMS\${UninstallShortcutName}"
  Delete "$SMPROGRAMS\TianruoOCR\${ShortcutName}"
  Delete "$SMPROGRAMS\TianruoOCR\${UninstallShortcutName}"
  Delete "$SMPROGRAMS\TianruoOCR\${LegacyShortcutName}"
  Delete "$SMPROGRAMS\TianruoOCR\${LegacyUninstallShortcutName}"
  RMDir "$SMPROGRAMS\TianruoOCR"

  Delete "$INSTDIR\tianruo-desktop.exe"
  Delete "$INSTDIR\tianruo-ocr.ico"
  Delete "$INSTDIR\probe.exe"
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\onnxruntime_providers_shared.dll"
  Delete "$INSTDIR\msvcp140.dll"
  Delete "$INSTDIR\msvcp140_1.dll"
  Delete "$INSTDIR\vcruntime140.dll"
  Delete "$INSTDIR\vcruntime140_1.dll"
  Delete "$INSTDIR\runtime.json"
  Delete "$INSTDIR\apply-update.ps1"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\ThirdPartyNotices.txt"
  Delete "$INSTDIR\Uninstall.exe"

  Delete "$INSTDIR\models\PP-OCRv6_small_det_onnx\inference.onnx"
  Delete "$INSTDIR\models\PP-OCRv6_small_det_onnx\inference.yml"
  Delete "$INSTDIR\models\PP-OCRv6_small_rec_onnx\inference.onnx"
  Delete "$INSTDIR\models\PP-OCRv6_small_rec_onnx\inference.yml"
  Delete "$INSTDIR\models\SHA256SUMS"
  Delete "$INSTDIR\models\manifest.toml"
  Delete "$INSTDIR\models\LICENSE"
  Delete "$INSTDIR\models\NOTICE"
  RMDir "$INSTDIR\models\PP-OCRv6_small_det_onnx"
  RMDir "$INSTDIR\models\PP-OCRv6_small_rec_onnx"
  RMDir "$INSTDIR\models"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR"
SectionEnd
