# Module home-manager : `services.easypeasyeffects.enable = true;`
self:
{ config, lib, pkgs, ... }:

let
  cfg = config.services.easypeasyeffects;
in
{
  options.services.easypeasyeffects = {
    enable = lib.mkEnableOption "EasyPeasyEffects, microphone effects for PipeWire";

    package = lib.mkOption {
      type = lib.types.package;
      # Binaire précompilé de la dernière release s'il existe (rien à compiler),
      # sinon compilé depuis les sources.
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "inputs.easypeasyeffects.packages.\${system}.default";
      description = "The EasyPeasyEffects package to use.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];

    systemd.user.services.easypeasyeffects = {
      Unit = {
        Description = "EasyPeasyEffects microphone effects";
        After = [ "pipewire.service" "wireplumber.service" ];
        Requires = [ "pipewire.service" ];
        PartOf = [ "pipewire.service" ];
      };
      Service = {
        ExecStart = "${lib.getExe cfg.package} daemon";
        Restart = "on-failure";
        RestartSec = 2;
        NoNewPrivileges = true;
        PrivateNetwork = true;
        RestrictAddressFamilies = "AF_UNIX";
      };
      Install.WantedBy = [ "pipewire.service" ];
    };
  };
}
