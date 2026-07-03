#!/bin/bash
# Build AppleMusicCord-Setup for Linux (experimental). Run: sh build_linux.sh
# Needs: python3, python3-tk, and playerctl at runtime.
cd "$(dirname "$0")"

echo "Installing build tools..."
python3 -m pip install -r requirements.txt pyinstaller

echo "Building AppleMusicCord-Setup..."
python3 -m PyInstaller --onefile --name AppleMusicCord-Setup applemusiccord.py

echo
if [ -f "dist/AppleMusicCord-Setup" ]; then
  echo "Done! Run: dist/AppleMusicCord-Setup"
  echo "Reminder: install playerctl (sudo apt install playerctl) and python3-tk."
else
  echo "Build failed, scroll up for the error."
fi
