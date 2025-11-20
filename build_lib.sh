#!/bin/sh

set -e

if ! command -v cargo &> /dev/null; then
/bin/sh ./rustup-init.sh -y
fi
source "$HOME/.cargo/env"

CARGO_CMD=`which cargo`
RUSTUP_CMD=`which rustup`
echo "pwd: ${PWD}"

export MACOSX_DEPLOYMENT_TARGET=11.0
export IPHONEOS_DEPLOYMENT_TARGET=14.3
export TVOS_DEPLOYMENT_TARGET=14.3

${RUSTUP_CMD} update
${RUSTUP_CMD} default stable

${RUSTUP_CMD} target add aarch64-apple-ios
${RUSTUP_CMD} target add aarch64-apple-ios-sim
${RUSTUP_CMD} target add x86_64-apple-ios
${RUSTUP_CMD} target add aarch64-apple-darwin
${RUSTUP_CMD} target add x86_64-apple-darwin
${RUSTUP_CMD} component add rust-src --toolchain nightly-x86_64-apple-darwin

${CARGO_CMD} build --target=aarch64-apple-ios -p wstunnel --features "clap" -r
${CARGO_CMD} build --target=x86_64-apple-ios -p wstunnel --features "clap" -r
${CARGO_CMD} build --target=aarch64-apple-ios-sim -p wstunnel --features "clap" -r

${CARGO_CMD} build --target=aarch64-apple-darwin -p wstunnel --features "clap" -r
${CARGO_CMD} build --target=x86_64-apple-darwin -p wstunnel --features "clap" -r
${CARGO_CMD} +nightly build -Zbuild-std=panic_abort,std --target=aarch64-apple-tvos -p wstunnel --features "clap" -r
${CARGO_CMD} +nightly build -Zbuild-std=panic_abort,std --target=aarch64-apple-tvos-sim -p wstunnel --features "clap" -r
${CARGO_CMD} +nightly build -Zbuild-std=panic_abort,std --target=x86_64-apple-tvos -p wstunnel --features "clap" -r

rm -rf "../libwstunnel_ios_Simulator.a"
lipo -create "target/aarch64-apple-ios-sim/release/libwstunnel.a" "target/x86_64-apple-ios/release/libwstunnel.a" -o "../libwstunnel_ios_Simulator.a"

rm -rf "../libwstunnel_Mac.a"
lipo -create "target/aarch64-apple-darwin/release/libwstunnel.a" "target/x86_64-apple-darwin/release/libwstunnel.a" -o "../libwstunnel_Mac.a"

rm -rf "../libwstunnel_tvos_Simulator.a"
lipo -create "target/aarch64-apple-tvos-sim/release/libwstunnel.a" "target/x86_64-apple-tvos/release/libwstunnel.a" -o "../libwstunnel_tvos_Simulator.a"

rm -rf "../wstunnel.xcframework"
xcodebuild -create-xcframework -library "../libwstunnel_Mac.a" -headers include \
    -library "../libwstunnel_ios_Simulator.a" -headers include \
    -library "target/aarch64-apple-tvos/release/libwstunnel.a" -headers include \
    -library "../libwstunnel_tvos_Simulator.a" -headers include \
    -library "target/aarch64-apple-ios/release/libwstunnel.a" -headers include \
    -output "../wstunnel.xcframework"

rm -rf "../libwstunnel_ios_Simulator.a"
rm -rf "../libwstunnel_Mac.a"
rm -rf "../libwstunneltvos_Simulator.a"
rm -rf "../libwstunnel_tvos_Simulator.a"
rm -rf "target/"
