Unicode True
SetCompressor /SOLID lzma
RequestExecutionLevel user
SilentInstall silent

!ifndef VERSION
  !define VERSION "1.1.0"
!endif
!ifndef BUILD_ID
  !define BUILD_ID "dev"
!endif
!ifndef PORTABLE_DIR
  !define PORTABLE_DIR "..\dist\portable"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\Yoink-Portable.exe"
!endif

Name "Yoink Portable"
Icon "icons\icon.ico"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Yoink\portable\${VERSION}-${BUILD_ID}"

Section "Launch"
  ; Fast path: already extracted for this exact build -> launch immediately
  IfFileExists "$INSTDIR\.ready" launch

  ; Remove older cached portable builds so disk usage stays bounded
  FindFirst $0 $1 "$LOCALAPPDATA\Yoink\portable\*"
  cleanup_loop:
    StrCmp $1 "" cleanup_done
    StrCmp $1 "." cleanup_next
    StrCmp $1 ".." cleanup_next
    StrCmp $1 "${VERSION}-${BUILD_ID}" cleanup_next
    RMDir /r "$LOCALAPPDATA\Yoink\portable\$1"
  cleanup_next:
    FindNext $0 $1
    Goto cleanup_loop
  cleanup_done:
  FindClose $0

  ; First run for this build: extract single-bundle payload once
  SetOutPath "$INSTDIR"
  File "${PORTABLE_DIR}\yoink.exe"
  File "${PORTABLE_DIR}\WebView2Loader.dll"

  SetOutPath "$INSTDIR\embedded_bins"
  File "${PORTABLE_DIR}\embedded_bins\yt-dlp.exe"
  File "${PORTABLE_DIR}\embedded_bins\ffmpeg.exe"
  File "${PORTABLE_DIR}\embedded_bins\ffprobe.exe"

  ; Mark extraction complete only after every file is written
  FileOpen $2 "$INSTDIR\.ready" w
  FileWrite $2 "${VERSION}-${BUILD_ID}"
  FileClose $2

launch:
  SetOutPath "$INSTDIR"
  Exec '"$INSTDIR\yoink.exe"'
SectionEnd
