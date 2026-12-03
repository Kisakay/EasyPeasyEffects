# Module NixOS : `programs.easypeasyeffects.enable = true;`
# Installe EasyPeasyEffects et son service systemd *utilisateur* (lancé avec PipeWire
# dans chaque session).
self:
{ config, lib, pkgs, ... }:

let
  cfg = config.programs.easypeasyeffects;
in
{
  options.programs.easypeasyeffects = {
    enable = lib.mkEnableOption "EasyPeasyEffects, microphone effects for PipeWire";

    package = lib.mkOption {
      type = lib.types.package;
      # Binaire précompilé de la dernière release s'il existe (rien à compiler),
      # sinon compilé depuis les sources.
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "inputs.easypeasyeffects.packages.\${system}.default";
      description = "The EasyPeasyEffects package to use.";
    };

    autostart = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Start the EasyPeasyEffects daemon with PipeWire in every user session, so
        the clean virtual microphone exists before the window is opened.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [{
      assertion = config.services.pipewire.enable;
      message = "programs.easypeasyeffects requires services.pipewire.enable = true.";
    }];

    environment.systemPackages = [ cfg.package ];
    systemd.packages = [ cfg.package ];
    systemd.user.services.easypeasyeffects.wantedBy = lib.mkIf cfg.autostart [ "pipewire.service" ];
  };
}
