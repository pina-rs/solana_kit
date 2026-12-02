{ pkgs, inputs, ... }:

let
  system = pkgs.stdenv.hostPlatform.system;
  # packages.surfpool at the ifiokjr/nixpkgs commit in devenv.yaml.
  # The package builds for x86_64-linux and aarch64-darwin. It throws on
  # aarch64-linux, and x86_64-darwin is not a flake output even though the
  # upstream tarball hash exists. Do not add a local derivation.
  exported = inputs.ifiokjr-nixpkgs.packages.${system} or { };
  surfpool = exported.surfpool or null;
in
{
  packages =
    if surfpool == null then
      throw ''
        Surfpool 1.8.0 is not exported for ${system}.
        ifiokjr/nixpkgs builds it for x86_64-linux and aarch64-darwin.
        aarch64-linux is rejected by that package, and x86_64-darwin is not a flake output.
      ''
    else
      [ surfpool ];
}
