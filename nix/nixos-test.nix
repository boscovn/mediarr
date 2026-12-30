{ self, pkgs }:

pkgs.testers.runNixOSTest {
  name = "mediarr-nixos-module";

  nodes = {
    tcp =
      { ... }:
      {
        imports = [ self.nixosModules.default ];

        networking.firewall.enable = true;

        services.mediarr = {
          enable = true;
          openFirewall = true;
          settings = {
            server = {
              host = "127.0.0.1";
              port = 3000;
            };
            auth = {
              local_enabled = true;
              registration_enabled = true;
              secure_cookies = false;
            };
            # Intentionally non-existent paths to verify optional (`-`) ReadWritePaths
            # do not crash systemd namespace setup.
            media = {
              movie_directory = "/srv/media/movies";
              tv_directory = "/srv/media/tv";
              download_directory = "/srv/downloads";
            };
            monitoring.enabled = false;
          };
        };
      };

    uds =
      { pkgs, ... }:
      {
        imports = [ self.nixosModules.default ];

        systemd.tmpfiles.rules = [
          "d '/srv/media' 0750 mediarr mediarr -"
          "d '/srv/media/movies' 0750 mediarr mediarr -"
          "d '/srv/media/tv' 0750 mediarr mediarr -"
          "d '/srv/media/downloads' 0750 mediarr mediarr -"
        ];

        # Simulate sops-nix / agenix rendering a secret config file into /run/secrets
        # outside /nix/store before mediarr.service starts.
        systemd.services.mediarr-secret-setup = {
          description = "Render runtime Mediarr config secret";
          before = [ "mediarr.service" ];
          requiredBy = [ "mediarr.service" ];
          serviceConfig = {
            Type = "oneshot";
            RemainAfterExit = true;
          };
          script = ''
            install -d -m 0755 /run/secrets
            cat > /run/secrets/mediarr.toml <<'EOF'
            [server]
            unix_socket = "/run/mediarr/mediarr.sock"
            unix_socket_mode = "0660"
            base_url = "http://localhost"

            [database]
            path = "/var/lib/mediarr-custom/mediarr.db"

            [media]
            movie_directory = "/srv/media/movies"
            tv_directory = "/srv/media/tv"
            download_directory = "/srv/media/downloads"

            [auth]
            local_enabled = true
            registration_enabled = true
            secure_cookies = false

            [monitoring]
            enabled = false
            EOF
            chown root:mediarr /run/secrets/mediarr.toml
            chmod 0440 /run/secrets/mediarr.toml
          '';
        };

        services.mediarr = {
          enable = true;
          dataDir = "/var/lib/mediarr-custom";
          configFile = "/run/secrets/mediarr.toml";
          readWritePaths = [ "/srv/media" ];
        };

        users.users.nginx.extraGroups = [ "mediarr" ];

        services.nginx = {
          enable = true;
          virtualHosts."localhost" = {
            default = true;
            locations."/" = {
              proxyPass = "http://unix:/run/mediarr/mediarr.sock";
              extraConfig = ''
                proxy_set_header Host $host;
                proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
                proxy_set_header X-Forwarded-Proto $scheme;
              '';
            };
          };
        };

        environment.systemPackages = [
          self.packages.${pkgs.stdenv.hostPlatform.system}.mediarr
        ];
      };
  };

  testScript = ''
    import json
    import re

    start_all()

    with subtest("TCP declarative settings mode"):
        tcp.wait_for_unit("mediarr.service")
        tcp.wait_for_open_port(3000)

        # Verify SQLite DB created under default dataDir with mediarr ownership
        tcp.wait_for_file("/var/lib/mediarr/mediarr.db")
        owner = tcp.succeed("stat -c '%U:%G' /var/lib/mediarr/mediarr.db").strip()
        assert owner == "mediarr:mediarr", f"unexpected DB owner: {owner}"

        # Verify /healthz endpoint
        health = json.loads(tcp.succeed("curl -fsS http://127.0.0.1:3000/healthz"))
        assert health["status"] == "ok", f"unexpected health status: {health}"
        assert health["database"] == "ok", f"unexpected db status: {health}"

        # Verify SSR /register page and bundled Tailwind CSS asset auto-discovery
        reg_html = tcp.succeed("curl -fsS http://127.0.0.1:3000/register")
        assert "Mediarr" in reg_html, "expected Mediarr title on /register"
        css_match = re.search(r'href="(/[^"]+\.css)"', reg_html)
        assert css_match is not None, "missing bundled stylesheet link in /register HTML"
        css_path = css_match.group(1)
        css_body = tcp.succeed(f"curl -fsS http://127.0.0.1:3000{css_path}")
        assert len(css_body) > 1000, f"expected compiled Tailwind CSS at {css_path}, got {len(css_body)} bytes"

        # Verify full Argon2id admin registration + SQLite write + session cookie + authenticated /
        tcp.succeed(
            "curl -fsS -c /tmp/cookies.txt -X POST "
            "-d 'email=admin@example.com&username=admin&password=SuperSecretPassword123!' "
            "http://127.0.0.1:3000/register"
        )
        discover_html = tcp.succeed("curl -fsS -b /tmp/cookies.txt http://127.0.0.1:3000/")
        assert "Discover" in discover_html or "admin" in discover_html, "authenticated Discover page did not render"

        # Verify firewall opened TCP port 3000
        tcp.succeed("iptables-save | grep -q -- '--dport 3000'")

    with subtest("UDS + runtime configFile + custom dataDir + readWritePaths + Nginx proxy"):
        uds.wait_for_unit("mediarr.service")
        uds.wait_for_unit("nginx.service")
        uds.wait_for_file("/run/mediarr/mediarr.sock")

        # Verify custom dataDir tmpfiles creation & DB initialization
        uds.wait_for_file("/var/lib/mediarr-custom/mediarr.db")
        custom_owner = uds.succeed("stat -c '%U:%G' /var/lib/mediarr-custom/mediarr.db").strip()
        assert custom_owner == "mediarr:mediarr", f"unexpected custom DB owner: {custom_owner}"

        # Verify Unix socket permissions & ownership
        sock_stat = uds.succeed("stat -c '%a %U:%G' /run/mediarr/mediarr.sock").strip()
        assert sock_stat == "660 mediarr:mediarr", f"unexpected UDS permissions: {sock_stat}"

        # Verify readWritePaths is configured on the systemd unit
        rw_paths = uds.succeed("systemctl show -p ReadWritePaths --value mediarr.service")
        assert "/srv/media" in rw_paths, f"expected /srv/media in ReadWritePaths, got: {rw_paths}"

        # Verify direct UDS healthcheck + Mediarr's own healthcheck subcommand over UDS
        uds_health = json.loads(
            uds.succeed("curl -fsS --unix-socket /run/mediarr/mediarr.sock http://localhost/healthz")
        )
        assert uds_health["status"] == "ok", f"unexpected UDS health: {uds_health}"
        uds.succeed("mediarr healthcheck --config /run/secrets/mediarr.toml")

        # Verify Nginx reverse proxy -> Unix socket
        uds.wait_for_open_port(80)
        proxy_health = json.loads(uds.succeed("curl -fsS http://127.0.0.1/healthz"))
        assert proxy_health["status"] == "ok", f"unexpected proxied health: {proxy_health}"
        proxy_reg = uds.succeed("curl -fsS http://127.0.0.1/register")
        assert "Mediarr" in proxy_reg, "expected Mediarr /register through Nginx UDS proxy"

        # Verify clean graceful restart & socket rebind
        uds.succeed("systemctl restart mediarr.service")
        uds.wait_for_unit("mediarr.service")
        uds.wait_for_file("/run/mediarr/mediarr.sock")
        post_restart = json.loads(uds.succeed("curl -fsS http://127.0.0.1/healthz"))
        assert post_restart["status"] == "ok", f"unexpected health after restart: {post_restart}"
  '';
}
