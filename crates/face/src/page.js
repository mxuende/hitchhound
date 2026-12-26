(function () {
  "use strict";
  var $ = function (id) { return document.getElementById(id); };
  var again = $("again"), save = $("save"), hint = $("hint"), sign = $("sign");
  if (again && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
    again.hidden = false;
    again.onclick = function () {
      document.querySelectorAll(".bar").forEach(function (b) {
        b.style.animationName = "none";
        b.getBoundingClientRect();
        b.style.animationName = "";
      });
    };
  }
  if (!save || !sign) return;
  save.hidden = hint.hidden = false;
  sign.querySelectorAll(".who").forEach(function (b) {
    var name = b.textContent;
    b.onclick = function () {
      var hide = b.getAttribute("aria-pressed") !== "true";
      b.setAttribute("aria-pressed", hide);
      b.textContent = hide ? hint.dataset.hidden : name;
    };
  });
  // Draws the sign, and only the sign, into a picture. Nothing leaves the page.
  save.onclick = function () {
    var w = 640, copy = sign.cloneNode(true), box = document.createElement("div");
    box.style.cssText = "position:absolute;left:-9999px;top:0;width:" + w + "px";
    box.appendChild(copy);
    document.body.appendChild(box);
    var h = Math.ceil(copy.getBoundingClientRect().height);
    var css = document.createElement("style");
    css.textContent = document.querySelector("style").textContent + "body{background:none}";
    var body = document.createElement("body");
    body.append(css, copy);
    var xml = new XMLSerializer().serializeToString(body);
    box.remove();
    var img = new Image();
    img.onload = function () {
      var c = document.createElement("canvas"), g = c.getContext("2d");
      c.width = w * 2;
      c.height = h * 2;
      g.scale(2, 2);
      g.drawImage(img, 0, 0);
      c.toBlob(function (b) {
        var a = document.createElement("a");
        a.href = URL.createObjectURL(b);
        a.download = save.dataset.file + ".png";
        a.click();
        setTimeout(function () { URL.revokeObjectURL(a.href); }, 10000);
      });
    };
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="' + w + '" height="' + h + '"><foreignObject width="100%" height="100%">' + xml + "</foreignObject></svg>");
  };
})();
