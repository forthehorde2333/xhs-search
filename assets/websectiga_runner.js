/* websectiga_runner.js — rquickjs 版 websectiga 运行器（无 require/process/fs/vm）。
 * 读取全局 __INPUT__ = {code, userAgent, platform, pageUrl}，构造浏览器环境并
 * 返回待执行的平台脚本源码字符串；脚本执行后通过 __WEBSECTIGA_GET_RESULT__()
 * 读取 seccallback 捕获的 websectiga。
 */
(function () {
  'use strict';
  var ROOT = globalThis;
  var env = ROOT.__WEBSECTIGA_ENV__;
  if (!env) throw new Error('websectiga env missing');
  var input = ROOT.__INPUT__ || {};
  var sourceCode = String(input.code || '');
  if (sourceCode.length < 1000 || !/\w+\(\)\(window,\{/.test(sourceCode)) {
    throw new Error('invalid scripting JSVMP code');
  }
  var UA = String(input.userAgent || 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36');
  var PLATFORM = String(input.platform || 'Win32');
  var PAGE_URL = String(input.pageUrl || 'https://www.xiaohongshu.com/explore?channel_id=homefeed_recommend');

  // ---- 最小 base64 / UTF-8 / URL / 定时器 / 随机数 shim ----
  var B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  function btoaShim(value) {
    var s = String(value);
    var out = '';
    for (var i = 0; i < s.length; i += 3) {
      var c0 = s.charCodeAt(i) & 255;
      var c1 = i + 1 < s.length ? (s.charCodeAt(i + 1) & 255) : NaN;
      var c2 = i + 2 < s.length ? (s.charCodeAt(i + 2) & 255) : NaN;
      out += B64.charAt(c0 >> 2);
      out += B64.charAt(((c0 & 3) << 4) | (isNaN(c1) ? 0 : c1 >> 4));
      out += isNaN(c1) ? '=' : B64.charAt(((c1 & 15) << 2) | (isNaN(c2) ? 0 : c2 >> 6));
      out += isNaN(c2) ? '=' : B64.charAt(c2 & 63);
    }
    return out;
  }
  function atobShim(value) {
    var s = String(value).replace(/[\t\n\f\r ]+/g, '');
    var out = '';
    for (var i = 0; i < s.length; i += 4) {
      var n = (B64.indexOf(s.charAt(i)) << 18) | (B64.indexOf(s.charAt(i + 1)) << 12)
        | ((s.charAt(i + 2) === '=' ? 0 : B64.indexOf(s.charAt(i + 2))) << 6)
        | (s.charAt(i + 3) === '=' ? 0 : B64.indexOf(s.charAt(i + 3)));
      out += String.fromCharCode((n >> 16) & 255);
      if (s.charAt(i + 2) !== '=') out += String.fromCharCode((n >> 8) & 255);
      if (s.charAt(i + 3) !== '=') out += String.fromCharCode(n & 255);
    }
    return out;
  }
  function URLShim(value) {
    var s = String(value);
    var m = /^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/([^\/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/.exec(s);
    if (!m) throw new TypeError('Invalid URL: ' + s);
    var protocol = m[1];
    var host = m[2] || '';
    var pathname = m[3] || '/';
    var search = m[4] || '';
    var hash = m[5] || '';
    var hostname = host;
    var port = '';
    var idx = host.lastIndexOf(':');
    if (idx > -1 && host.indexOf(']') < idx) {
      hostname = host.slice(0, idx);
      port = host.slice(idx + 1);
    }
    this.href = s;
    this.protocol = protocol;
    this.host = host;
    this.hostname = hostname;
    this.port = port;
    this.pathname = pathname;
    this.search = search;
    this.hash = hash;
    this.origin = protocol + '//' + host;
  }
  URLShim.prototype.toString = function () { return this.href; };
  function setTimeoutShim() { return 0; }
  function clearTimeoutShim() {}
  var consoleShim = { log: function () {}, warn: function () {}, error: function () {}, info: function () {}, debug: function () {} };
  var cryptoShim = {
    getRandomValues: function (arr) {
      for (var i = 0; i < arr.length; i++) arr[i] = Math.floor(Math.random() * 256);
      return arr;
    },
    randomUUID: function () {
      return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, function (c) {
        var r = Math.floor(Math.random() * 16);
        var v = c === 'x' ? r : ((r & 3) | 8);
        return v.toString(16);
      });
    }
  };
  var performanceShim = { now: function () { return Date.now(); } };
  function utf8Encode(str) {
    var out = [];
    for (var i = 0; i < str.length; i++) {
      var code = str.codePointAt(i);
      if (code > 0xffff) i++;
      if (code < 0x80) out.push(code);
      else if (code < 0x800) out.push(0xc0 | (code >> 6), 0x80 | (code & 63));
      else if (code < 0x10000) out.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
      else out.push(0xf0 | (code >> 18), 0x80 | ((code >> 12) & 63), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
    }
    return out;
  }
  function utf8Decode(bytes) {
    var out = '';
    for (var i = 0; i < bytes.length;) {
      var b = bytes[i++];
      var code;
      if (b < 0x80) code = b;
      else if (b < 0xe0) { code = ((b & 31) << 6) | (bytes[i++] & 63); }
      else if (b < 0xf0) { code = ((b & 15) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63); }
      else { code = ((b & 7) << 18) | ((bytes[i++] & 63) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63); }
      if (code > 0xffff) {
        code -= 0x10000;
        out += String.fromCharCode(0xd800 | (code >> 10), 0xdc00 | (code & 1023));
      } else out += String.fromCharCode(code);
    }
    return out;
  }
  function TextEncoderShim() {}
  TextEncoderShim.prototype.encode = function (str) {
    var bytes = utf8Encode(String(str));
    var arr = new Uint8Array(bytes.length);
    for (var i = 0; i < bytes.length; i++) arr[i] = bytes[i];
    return arr;
  };
  function TextDecoderShim() {}
  TextDecoderShim.prototype.decode = function (bytes) {
    var arr = [];
    for (var i = 0; i < bytes.length; i++) arr.push(bytes[i]);
    return utf8Decode(arr);
  };
  var escapeShim = (typeof escape !== 'undefined') ? escape : function (s) {
    return String(s).replace(/[^A-Za-z0-9@*_+\-./]/g, function (c) {
      var code = c.charCodeAt(0);
      return code < 256 ? '%' + (code < 16 ? '0' : '') + code.toString(16).toUpperCase() : '%u' + code.toString(16).toUpperCase();
    });
  };
  ROOT.URL = URLShim;
  ROOT.atob = atobShim;
  ROOT.btoa = btoaShim;
  ROOT.setTimeout = setTimeoutShim;
  ROOT.clearTimeout = clearTimeoutShim;
  ROOT.console = consoleShim;
  ROOT.crypto = cryptoShim;
  ROOT.performance = performanceShim;
  ROOT.TextEncoder = TextEncoderShim;
  ROOT.TextDecoder = TextDecoderShim;
  if (typeof ROOT.escape === 'undefined') ROOT.escape = escapeShim;

  function nativeInstance(name) {
    var pair = env.getNativeProto(name, {});
    var Ctor = pair[0];
    var instance = pair[1];
    delete instance.toString;
    delete instance[Symbol.toStringTag];
    Object.defineProperty(Ctor.prototype, Symbol.toStringTag, {
      value: name,
      configurable: true,
    });
    return [Ctor, instance];
  }
  function defineReadonly(proto, values) {
    for (var key in values) {
      if (!Object.prototype.hasOwnProperty.call(values, key)) continue;
      var value = values[key];
      Object.defineProperty(proto, key, {
        get: env.setFuncNative(function get() { return value; }, 'get ' + key, 0),
        enumerable: true,
        configurable: true,
      });
    }
  }

  var winPair = nativeInstance('Window');
  var Window = winPair[0];
  var fakeWindow = winPair[1];
  delete fakeWindow.toString;
  delete fakeWindow[Symbol.toStringTag];
  Object.defineProperty(Window.prototype, Symbol.toStringTag, { value: 'Window', configurable: true });
  var navPair = nativeInstance('Navigator');
  var Navigator = navPair[0];
  var fakeNavigator = navPair[1];
  defineReadonly(Navigator.prototype, {
    appCodeName: 'Mozilla',
    appName: 'Netscape',
    appVersion: UA.slice(8),
    cookieEnabled: true,
    hardwareConcurrency: 8,
    language: 'zh-CN',
    languages: Object.freeze(['zh-CN', 'zh', 'en']),
    maxTouchPoints: 0,
    platform: PLATFORM,
    product: 'Gecko',
    productSub: '20030107',
    userAgent: UA,
    vendor: 'Google Inc.',
    webdriver: false,
  });

  var locPair = env.getNativeProto('Location', {});
  var Location = locPair[0];
  var fakeLocation = locPair[1];
  delete fakeLocation.toString;
  delete fakeLocation[Symbol.toStringTag];
  Object.defineProperty(Location.prototype, Symbol.toStringTag, { value: 'Location', configurable: true });
  var parsedUrl = new URLShim(PAGE_URL);
  defineReadonly(Location.prototype, {
    href: PAGE_URL,
    protocol: parsedUrl.protocol,
    host: parsedUrl.host,
    hostname: parsedUrl.hostname,
    port: parsedUrl.port,
    pathname: parsedUrl.pathname,
    search: parsedUrl.search,
    hash: parsedUrl.hash,
    origin: parsedUrl.origin,
  });
  Location.prototype.toString = env.setFuncNative(function toString() { return PAGE_URL; }, 'toString', 0);

  var divPair = env.getNativeProto('HTMLDivElement', {});
  var HTMLDivElement = divPair[0];
  var divInstance = divPair[1];
  delete divInstance.toString;
  delete divInstance[Symbol.toStringTag];
  Object.defineProperty(HTMLDivElement.prototype, Symbol.toStringTag, { value: 'HTMLDivElement', configurable: true });
  var appendCalls = 0;
  var appendSelfCalls = 0;
  HTMLDivElement.prototype.getAttribute = env.setFuncNative(function getAttribute() { return null; }, 'getAttribute', 1);
  HTMLDivElement.prototype.setAttribute = env.setFuncNative(function setAttribute() {}, 'setAttribute', 2);
  HTMLDivElement.prototype.appendChild = env.setFuncNative(function appendChild(child) {
    appendCalls += 1;
    if (child === this) appendSelfCalls += 1;
    throw new TypeError('Illegal invocation');
  }, 'appendChild', 1);
  Object.defineProperty(HTMLDivElement.prototype, 'style', {
    get: env.setFuncNative(function get() { return {}; }, 'get style', 0),
    configurable: true,
  });

  var htmlPair = env.getNativeProto('HTMLHtmlElement', {});
  var HTMLHtmlElement = htmlPair[0];
  var fakeDocumentElement = htmlPair[1];
  delete fakeDocumentElement.toString;
  delete fakeDocumentElement[Symbol.toStringTag];
  Object.defineProperty(HTMLHtmlElement.prototype, Symbol.toStringTag, { value: 'HTMLHtmlElement', configurable: true });
  HTMLHtmlElement.prototype.getAttribute = env.setFuncNative(function getAttribute() { return null; }, 'getAttribute', 1);

  var bodyPair = env.getNativeProto('HTMLBodyElement', {});
  var HTMLBodyElement = bodyPair[0];
  var fakeBody = bodyPair[1];
  delete fakeBody.toString;
  delete fakeBody[Symbol.toStringTag];
  Object.defineProperty(HTMLBodyElement.prototype, Symbol.toStringTag, { value: 'HTMLBodyElement', configurable: true });
  HTMLBodyElement.prototype.appendChild = env.setFuncNative(function appendChild(child) { return child; }, 'appendChild', 1);

  var docPair = env.getNativeProto('HTMLDocument', {});
  var HTMLDocument = docPair[0];
  var fakeDocument = docPair[1];
  delete fakeDocument.toString;
  delete fakeDocument[Symbol.toStringTag];
  Object.defineProperty(HTMLDocument.prototype, Symbol.toStringTag, { value: 'HTMLDocument', configurable: true });
  HTMLDocument.prototype.createElement = env.setFuncNative(function createElement(tag) {
    if (String(tag).toLowerCase() === 'div') return Object.create(HTMLDivElement.prototype);
    return Object.create(HTMLDivElement.prototype);
  }, 'createElement', 1);
  HTMLDocument.prototype.addEventListener = env.setFuncNative(function addEventListener() {}, 'addEventListener', 2);
  HTMLDocument.prototype.removeEventListener = env.setFuncNative(function removeEventListener() {}, 'removeEventListener', 2);
  defineReadonly(HTMLDocument.prototype, {
    body: fakeBody,
    documentElement: fakeDocumentElement,
    domain: 'xiaohongshu.com',
    hidden: false,
    referrer: '',
    title: '',
    URL: PAGE_URL,
    visibilityState: 'visible',
  });

  var extPair = env.getNativeProto('External', {});
  var External = extPair[0];
  var fakeExternal = extPair[1];
  delete fakeExternal.toString;
  delete fakeExternal[Symbol.toStringTag];
  Object.defineProperty(External.prototype, Symbol.toStringTag, { value: 'External', configurable: true });
  External.prototype.toString = env.setFuncNative(function toString() { return '[object External]'; }, 'toString', 0);

  var imgPair = env.getNativeProto('HTMLImageElement', {});
  var HTMLImageElement = imgPair[0];
  var imgInstance = imgPair[1];
  delete imgInstance.toString;
  delete imgInstance[Symbol.toStringTag];
  Object.defineProperty(HTMLImageElement.prototype, Symbol.toStringTag, { value: 'HTMLImageElement', configurable: true });
  var imgKeys = ['alt', 'src', 'srcset', 'sizes', 'crossOrigin', 'useMap', 'isMap',
    'width', 'height', 'naturalWidth', 'naturalHeight', 'complete',
    'currentSrc', 'referrerPolicy'];
  for (var ii = 0; ii < imgKeys.length; ii++) {
    (function (key) {
      Object.defineProperty(HTMLImageElement.prototype, key, {
        get: env.setFuncNative(function get() { return ''; }, 'get ' + key, 0),
        set: env.setFuncNative(function set() {}, 'set ' + key, 1),
        configurable: true,
        enumerable: true,
      });
    })(imgKeys[ii]);
  }
  var Image = env.setFuncNative(function Image() {
    return Object.create(HTMLImageElement.prototype);
  }, 'Image', 0);
  Image.prototype = HTMLImageElement.prototype;

  var scrPair = env.getNativeProto('Screen', {});
  var Screen = scrPair[0];
  var fakeScreen = scrPair[1];
  delete fakeScreen.toString;
  delete fakeScreen[Symbol.toStringTag];
  Object.defineProperty(Screen.prototype, Symbol.toStringTag, { value: 'Screen', configurable: true });
  defineReadonly(Screen.prototype, {
    width: 1920,
    height: 1080,
    availWidth: 1920,
    availHeight: 1040,
    colorDepth: 24,
    pixelDepth: 24,
  });

  var histPair = env.getNativeProto('History', {});
  var History = histPair[0];
  var fakeHistory = histPair[1];
  delete fakeHistory.toString;
  delete fakeHistory[Symbol.toStringTag];
  Object.defineProperty(History.prototype, Symbol.toStringTag, { value: 'History', configurable: true });
  defineReadonly(History.prototype, { length: 1, state: null });

  var nativeAtob = env.setFuncNative(function atob(value) { return atobShim(value); }, 'atob', 1);
  var nativeBtoa = env.setFuncNative(function btoa(value) { return btoaShim(value); }, 'btoa', 1);

  Object.assign(fakeWindow, {
    Array: Array,
    Boolean: Boolean,
    Date: Date,
    Function: Function,
    Image: Image,
    JSON: JSON,
    Location: Location,
    Math: Math,
    Navigator: Navigator,
    Number: Number,
    Object: Object,
    RegExp: RegExp,
    String: String,
    Window: Window,
    atob: nativeAtob,
    btoa: nativeBtoa,
    console: consoleShim,
    document: fakeDocument,
    escape: escapeShim,
    external: fakeExternal,
    frames: null,
    history: fakeHistory,
    location: fakeLocation,
    navigator: fakeNavigator,
    screen: fakeScreen,
    encodeURIComponent: encodeURIComponent,
    setTimeout: setTimeoutShim,
    clearTimeout: clearTimeoutShim,
  });
  fakeWindow.window = fakeWindow;
  fakeWindow.self = fakeWindow;
  fakeWindow.top = fakeWindow;
  fakeWindow.parent = fakeWindow;
  fakeWindow.frames = [fakeWindow];

  var result = '';
  fakeWindow.seccallback = env.setFuncNative(function seccallback(value) {
    result = String(value || '');
  }, 'seccallback', 1);

  ROOT.__WEBSECTIGA_GET_RESULT__ = function () { return result; };

  env.init({
    window: fakeWindow,
    document: fakeDocument,
    navigator: fakeNavigator,
    location: fakeLocation,
  });
  ROOT.window = fakeWindow;
  ROOT.self = fakeWindow;
  ROOT.top = fakeWindow;
  ROOT.parent = fakeWindow;
  ROOT.document = fakeDocument;
  ROOT.navigator = fakeNavigator;
  ROOT.location = fakeLocation;
  ROOT.frames = [fakeWindow];

  ROOT.__WEBSECTIGA_SOURCE__ = sourceCode;
})()
