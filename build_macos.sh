#!/bin/bash
# Build AppleMusicCord-Setup for macOS. Run on a Mac: sh build_macos.sh
cd "$(dirname "$0")"

echo "Installing build tools..."
python3 -m pip install -r requirements.txt pyinstaller

echo "Building AppleMusicCord-Setup..."
python3 -m PyInstaller --onefile --windowed --name AppleMusicCord-Setup applemusiccord.py

echo
if [ -d "dist/AppleMusicCord-Setup.app" ] || [ -f "dist/AppleMusicCord-Setup" ]; then
  echo "Done! Your installer is in the dist folder."
  open dist
else
  echo "Build failed, scroll up for the error."
fi
