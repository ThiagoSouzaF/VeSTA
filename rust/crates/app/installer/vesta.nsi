; O instalador do VeSTA, para o usuário atual e sem pedir administrador. Quem gera é `scripts/package.cjs`.
; A mesma chave de registro da versão em Electron, para que esta entre no lugar dela.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "MUI2.nsh"

; Um teste usa outra chave e outro atalho, para não tocar no VeSTA instalado.
!ifndef ID
  !define ID "2c9a809c-9856-5726-a697-0f2864c385d6"
!endif
!ifndef SHORTCUT
  !define SHORTCUT "VeSTA"
!endif
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${ID}"
!define UNINSTALLER "Uninstall VeSTA.exe"

Name "VeSTA"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\VeSTA"
InstallDirRegKey HKCU "Software\${ID}" "InstallLocation"
BrandingText "VeSTA ${VERSION}"

VIProductVersion "${VERSION_NUMBERS}.0"
VIAddVersionKey "ProductName" "VeSTA"
VIAddVersionKey "FileDescription" "Instalador do VeSTA"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "VeSTA"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\VeSTA.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "PortugueseBR"

; O VeSTA pode ainda estar fechando: espera até 30 s que ele solte o executável.
!macro WaitClosed un
Function ${un}WaitClosed
  StrCpy $0 0
  ${DoWhile} ${FileExists} "$INSTDIR\VeSTA.exe"
    ClearErrors
    FileOpen $1 "$INSTDIR\VeSTA.exe" a
    ${IfNot} ${Errors}
      FileClose $1
      ${ExitDo}
    ${EndIf}
    IntOp $0 $0 + 1
    ${If} $0 > 60
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Feche o VeSTA para continuar." /SD IDCANCEL IDRETRY retry
      SetErrorLevel 2
      Quit
      retry:
      StrCpy $0 0
    ${EndIf}
    Sleep 500
  ${Loop}
FunctionEnd
!macroend
!insertmacro WaitClosed ""
!insertmacro WaitClosed "un."

; A memória pode sobreviver um instante ao VeSTA. Um executável em uso não se apaga, mas muda de nome.
!macro FreeMemory
  Delete "$INSTDIR\resources\ai-memory.old.exe"
  ClearErrors
  Delete "$INSTDIR\resources\ai-memory.exe"
  ${If} ${Errors}
    Rename "$INSTDIR\resources\ai-memory.exe" "$INSTDIR\resources\ai-memory.old.exe"
    Delete /REBOOTOK "$INSTDIR\resources\ai-memory.old.exe"
  ${EndIf}
!macroend

; Só os arquivos que a versão em Electron punha aqui; o que for de outra origem fica.
!macro RemoveElectron
  ${If} ${FileExists} "$INSTDIR\resources\app.asar"
    Delete "$INSTDIR\*.pak"
    Delete "$INSTDIR\locales\*.pak"
    RMDir "$INSTDIR\locales"
    Delete "$INSTDIR\LICENSE.electron.txt"
    Delete "$INSTDIR\LICENSES.chromium.html"
    Delete "$INSTDIR\d3dcompiler_47.dll"
    Delete "$INSTDIR\dxcompiler.dll"
    Delete "$INSTDIR\dxil.dll"
    Delete "$INSTDIR\ffmpeg.dll"
    Delete "$INSTDIR\libEGL.dll"
    Delete "$INSTDIR\libGLESv2.dll"
    Delete "$INSTDIR\vk_swiftshader.dll"
    Delete "$INSTDIR\vk_swiftshader_icd.json"
    Delete "$INSTDIR\vulkan-1.dll"
    Delete "$INSTDIR\icudtl.dat"
    Delete "$INSTDIR\snapshot_blob.bin"
    Delete "$INSTDIR\v8_context_snapshot.bin"
    Delete "$INSTDIR\uninstallerIcon.ico"
    Delete "$INSTDIR\resources\app-update.yml"
    Delete "$INSTDIR\resources\elevate.exe"
    Delete "$INSTDIR\resources\app.asar"
  ${EndIf}
!macroend

; As pastas que são inteiras do VeSTA: saem antes de instalar, para não sobrar arquivo de versão antiga.
!macro RemoveBundled
  RMDir /r "$INSTDIR\resources\skills"
  RMDir /r "$INSTDIR\resources\systems"
  RMDir /r "$INSTDIR\resources\mobile"
!macroend

Section
  Call WaitClosed
  !insertmacro FreeMemory
  !insertmacro RemoveElectron
  !insertmacro RemoveBundled

  SetOutPath "$INSTDIR"
  ClearErrors
  File /r "${STAGE}\*"
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "Não deu para gravar os arquivos do VeSTA." /SD IDOK
    SetErrorLevel 3
    Quit
  ${EndIf}
  WriteUninstaller "$INSTDIR\${UNINSTALLER}"

  CreateShortcut "$SMPROGRAMS\${SHORTCUT}.lnk" "$INSTDIR\VeSTA.exe"
  WriteRegStr HKCU "Software\${ID}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "VeSTA ${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\VeSTA.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "VeSTA"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0

  ; O Explorer guarda o ícone antigo até ser avisado (SHCNE_ASSOCCHANGED).
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  ; A atualização pede para reabrir o VeSTA.
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "--force-run" $1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\VeSTA.exe"'
  ${EndIf}
SectionEnd

; Os dados do usuário (%APPDATA%\VeSTA) ficam.
Section "Uninstall"
  Call un.WaitClosed
  !insertmacro FreeMemory
  !insertmacro RemoveBundled
  Delete "$INSTDIR\resources\AI-MEMORY-LICENSE"
  Delete "$INSTDIR\resources\MERMAID-LICENSE"
  Delete "$INSTDIR\resources\mermaid.min.js"
  RMDir "$INSTDIR\resources"
  Delete "$INSTDIR\VeSTA.exe"
  Delete "$INSTDIR\${UNINSTALLER}"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${SHORTCUT}.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\${ID}"
SectionEnd
