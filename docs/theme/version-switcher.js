(function () {
    "use strict";

    var scriptEl = document.currentScript;
    if (!scriptEl || !scriptEl.src) {
        return;
    }

    // Resolve this book's root URL from ".../theme/version-switcher[-hash].js"
    // (mdBook 0.5+ fingerprints additional-js filenames with a content hash).
    var scriptUrl;
    try {
        scriptUrl = new URL(scriptEl.src, window.location.href);
    } catch (_) {
        return;
    }

    var match = scriptUrl.pathname.match(
        /^(.*\/)theme\/version-switcher(?:-[0-9a-f]+)?\.js$/i
    );
    var bookRootUrl;
    if (match) {
        bookRootUrl = new URL(match[1], scriptUrl.origin);
    } else if (typeof path_to_root === "string") {
        bookRootUrl = new URL(path_to_root || "./", window.location.href);
    } else {
        return;
    }

    function currentRelativePage() {
        var pagePath = window.location.pathname;
        if (pagePath.startsWith(bookRootUrl.pathname)) {
            return pagePath.slice(bookRootUrl.pathname.length);
        }
        return "";
    }

    function navigateToVersion(siteRootUrl, targetPath) {
        var targetBookUrl = new URL(targetPath || "./", siteRootUrl);
        var relPage = currentRelativePage();
        var hash = window.location.hash || "";

        if (!relPage || relPage === "index.html") {
            window.location.href = targetBookUrl.href + hash;
            return;
        }

        var candidateUrl = new URL(relPage, targetBookUrl);
        fetch(candidateUrl.href, { method: "HEAD" })
            .then(function (resp) {
                if (resp.ok) {
                    window.location.href = candidateUrl.href + hash;
                } else {
                    window.location.href = targetBookUrl.href;
                }
            })
            .catch(function () {
                window.location.href = targetBookUrl.href;
            });
    }

    function renderSwitcher(meta, versionsData, siteRootUrl) {
        var versions = Array.isArray(versionsData.versions)
            ? versionsData.versions
            : [];
        if (versions.length === 0) {
            return;
        }

        var rightButtons = document.querySelector(
            "#mdbook-menu-bar .right-buttons, #menu-bar .right-buttons"
        );
        if (!rightButtons) {
            return;
        }

        var wrapper = document.createElement("span");
        wrapper.className = "mediarr-version-switcher";

        var select = document.createElement("select");
        select.className = "mediarr-version-select";
        select.setAttribute("aria-label", "Documentation version");
        select.title = "Switch documentation version";

        versions.forEach(function (v) {
            var option = document.createElement("option");
            option.value = v.id;
            option.textContent = v.label || v.id;
            if (v.id === meta.id) {
                option.selected = true;
            }
            select.appendChild(option);
        });

        select.addEventListener("change", function () {
            var chosen = versions.find(function (v) {
                return v.id === select.value;
            });
            if (!chosen || chosen.id === meta.id) {
                return;
            }
            navigateToVersion(siteRootUrl, chosen.path);
        });

        wrapper.appendChild(select);
        rightButtons.insertBefore(wrapper, rightButtons.firstChild);
    }

    function renderBanner(meta, versionsData, siteRootUrl) {
        var versions = Array.isArray(versionsData.versions)
            ? versionsData.versions
            : [];
        var latest = versions.find(function (v) {
            return v.is_latest;
        });

        // No banner needed if viewing the latest stable release,
        // or if no stable release exists yet.
        if (meta.is_latest || !latest) {
            return;
        }

        var mainEl = document.querySelector("#mdbook-content main, #content main");
        if (!mainEl) {
            return;
        }

        var banner = document.createElement("div");
        banner.className =
            "mediarr-version-banner" +
            (meta.is_dev ? " mediarr-version-banner--dev" : "");
        banner.setAttribute("role", "note");

        var text = document.createElement("span");
        if (meta.is_dev) {
            text.textContent =
                "You are viewing unreleased development documentation (main). ";
        } else {
            text.textContent =
                "You are viewing documentation for " +
                (meta.label || meta.id) +
                ". ";
        }

        var link = document.createElement("a");
        link.href = new URL(latest.path || "./", siteRootUrl).href;
        link.textContent = "Switch to latest (" + latest.id + ")";
        link.addEventListener("click", function (ev) {
            ev.preventDefault();
            navigateToVersion(siteRootUrl, latest.path);
        });

        banner.appendChild(text);
        banner.appendChild(link);
        mainEl.insertBefore(banner, mainEl.firstChild);
    }

    function init() {
        var metaUrl = new URL("book-version.json", bookRootUrl);
        fetch(metaUrl.href)
            .then(function (resp) {
                if (!resp.ok) {
                    return null;
                }
                return resp.json();
            })
            .then(function (meta) {
                if (!meta || !meta.versions_json) {
                    return;
                }
                var versionsUrl = new URL(meta.versions_json, bookRootUrl);
                var siteRootUrl = new URL("./", versionsUrl);

                return fetch(versionsUrl.href)
                    .then(function (resp) {
                        if (!resp.ok) {
                            return null;
                        }
                        return resp.json();
                    })
                    .then(function (versionsData) {
                        if (!versionsData) {
                            return;
                        }
                        renderSwitcher(meta, versionsData, siteRootUrl);
                        renderBanner(meta, versionsData, siteRootUrl);
                    });
            })
            .catch(function () {
                // Local single-version `mdbook serve` has no version metadata; fail silently.
            });
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", init);
    } else {
        init();
    }
})();
