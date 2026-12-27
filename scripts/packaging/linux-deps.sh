#!/usr/bin/env bash
set -eu
sudo apt-get update -qq
sudo apt-get install -y build-essential cmake clang libclang-dev pkg-config nasm libssl-dev libasound2-dev libxkbcommon-x11-dev libxcb1-dev libx11-xcb-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-randr0-dev libxi-dev libxrender-dev libwayland-dev libfontconfig1-dev libdbus-1-dev libudev-dev libvulkan-dev libgtk-3-dev libzstd-dev squashfs-tools
