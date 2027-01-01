{ pkgs, inputs, ... }:

let
  system = pkgs.stdenv.hostPlatform.system;
  # packages.surfpool at the ifiokjr/nixpkgs commit in devenv.yaml.
  # The package builds for x86_64-linux and aarch64-darwin. It throws on
  # aarch64-linux, and x86_64-darwin is not a flake output even though the
  # upstream tarball hash exists. Do not add a local derivation.
  exported = inputs.ifiokjr-nixpkgs.packages.${system} or { };
  surfpool = exported.surfpool or null;
  # mdt at the separate release-tooling input and monochange at the separate
  # monochange input in devenv.yaml. Keeping them off the Surfpool input means
  # a release-tooling bump cannot move the Surfpool CLI.
  release_tooling = inputs.ifiokjr-release-tooling.packages.${system} or { };
  monochange_tooling = inputs.ifiokjr-nixpkgs-monochange.packages.${system} or { };
  monochange = monochange_tooling.monochange or null;
  mdt = release_tooling.mdt or null;
in
{
  packages =
    if surfpool == null then
      throw ''
        Surfpool 1.12.0 is not exported for ${system}.
        ifiokjr/nixpkgs builds it for x86_64-linux and aarch64-darwin.
        aarch64-linux is rejected by that package, and x86_64-darwin is not a flake output.
      ''
    else if monochange == null || mdt == null then
      throw ''
        Release tooling is not exported for ${system}.
        The monochange input publishes monochange 0.27.1 and the release-tooling
        input publishes mdt 0.9.10 for x86_64-linux and aarch64-darwin.
      ''
    else
      [ surfpool monochange mdt ];
}
