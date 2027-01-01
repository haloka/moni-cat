#!/bin/bash
# 打成 target/MoniCat.app 和对应的 zip：Apple 芯片，临时签名。只能在 Mac 上运行。
set -euo pipefail
cd "$(dirname "$0")/../.."

# 发布版面向 macOS 26；给旧系统自己打包时可以在外面改低。
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-26.0}
target=aarch64-apple-darwin
# 发布时用标签当版本号，程序里检查更新也看它；自己打包时没有。
version=$(printf '%s' "${MONI_VERSION:-}" | sed -n 's/^ *v\([0-9][0-9.]*\) *$/\1/p')
version=${version:-$(cargo pkgid -p moni-cat-mac | sed 's/.*[#@]//')}
app=target/MoniCat.app

cargo build -p moni-cat-mac --release --target "$target"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/zh.lproj" "$app/Contents/Resources/en.lproj" "$app/Contents/Resources/ja.lproj"
cp "target/$target/release/moni-cat-mac" "$app/Contents/MacOS/"
cat > "$app/Contents/Resources/zh.lproj/InfoPlist.strings" <<'STRINGS'
"CFBundleDisplayName" = "墨霓";
"CFBundleName" = "墨霓";
"NSLocalNetworkUsageDescription" = "在动物园里和同事的动物见面、对战时，要直接连到他们的电脑。";
STRINGS
cat > "$app/Contents/Resources/en.lproj/InfoPlist.strings" <<'STRINGS'
"CFBundleDisplayName" = "Moni";
"CFBundleName" = "Moni";
"NSLocalNetworkUsageDescription" = "The zoo connects directly to your colleagues' computers so your pets can meet and play.";
STRINGS
cat > "$app/Contents/Resources/ja.lproj/InfoPlist.strings" <<'STRINGS'
"CFBundleDisplayName" = "モニ";
"CFBundleName" = "モニ";
"NSLocalNetworkUsageDescription" = "動物園で同僚の動物と会ったり対戦したりするために、相手のパソコンへ直接つなぎます。";
STRINGS
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>moni-cat-mac</string>
    <key>CFBundleIdentifier</key><string>local.moni-cat</string>
    <key>CFBundleName</key><string>Moni</string>
    <key>CFBundleLocalizations</key>
    <array>
        <string>zh</string>
        <string>en</string>
        <string>ja</string>
    </array>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSLocalNetworkUsageDescription</key>
    <string>The zoo connects directly to your colleagues' computers so your pets can meet and play.</string>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
rm -f target/moni-cat-macos-arm64.zip
ditto -c -k --keepParent "$app" target/moni-cat-macos-arm64.zip
echo "好了: $app"
