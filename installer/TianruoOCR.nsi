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

OutFile "${OutputExe}"
InstallDir "$LOCALAPPDATA\Programs\TianruoOCR"
RequestExecutionLevel user
ShowInstDetails show
ShowUnInstDetails show

!include "MUI2.nsh"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

VIProductVersion "${AppVersion}.0"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductName" "天若 OCR"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductVersion" "${AppVersion}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "FileDescription" "天若 OCR Windows x64 安装程序"

Section "Install"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File /r "${StageDir}\*.*"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "DisplayName" "天若 OCR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "DisplayVersion" "${AppVersion}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TianruoOCR" "NoRepair" 1

  CreateDirectory "$SMPROGRAMS\TianruoOCR"
  CreateShortcut "$SMPROGRAMS\TianruoOCR\天若 OCR.lnk" "$INSTDIR\tianruo-desktop.exe"
  CreateShortcut "$SMPROGRAMS\TianruoOCR\卸载天若 OCR.lnk" "$INSTDIR\Uninstall.exe"
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$SMPROGRAMS\TianruoOCR\天若 OCR.lnk"
  Delete "$SMPROGRAMS\TianruoOCR\卸载天若 OCR.lnk"
  RMDir "$SMPROGRAMS\TianruoOCR"

  Delete "$INSTDIR\tianruo-desktop.exe"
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
