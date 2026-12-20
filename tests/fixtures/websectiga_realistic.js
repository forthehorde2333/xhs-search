var boot = function () {
  return function (w, o) {
    function fnv(s) {
      var x = 0x811c9dc5;
      s = String(s);
      for (var i = 0; i < s.length; i++) {
        x ^= s.charCodeAt(i) & 255;
        x = Math.imul(x, 16777619) >>> 0;
        x = ((x << 7) | (x >>> 25)) >>> 0;
      }
      var h = (x >>> 0).toString(16);
      while (h.length < 8) h = '0' + h;
      return h;
    }
    var vals = [
      w.navigator.userAgent,
      w.navigator.platform,
      w.location.href,
      w.document.URL,
      w.document.domain,
      w.navigator.language,
      String(w.navigator.hardwareConcurrency),
      w.btoa('xhs' + String(w.navigator.userAgent).length) + '|' + w.atob(w.btoa('xhs80')),
    ];
    var parts = [];
    for (var i = 0; i < vals.length; i++) parts.push(fnv(vals[i]));
    var token = parts.join('');
    while (token.length < 64) token += '0';
    w.seccallback(token.slice(0, 64));
  };
};
boot()(window,{});
/* JSVMP-like padding: deterministic offline fixture */
/* JSVMP-like padding: deterministic offline fixture */
/* JSVMP-like padding: deterministic offline fixture */