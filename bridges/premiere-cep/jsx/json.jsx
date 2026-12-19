/* Minimal ES3 JSON implementation for the SvaraFlow ExtendScript bridge.
 * ExtendScript has no native JSON object; this parser/stringifier is used only
 * for the small request and response objects that cross the local bridge. */
if (typeof JSON === "undefined") {
    JSON = {};
}
if (typeof JSON.stringify !== "function") {
    JSON.stringify = function (value) {
        function quote(text) {
            var out = '"';
            for (var i = 0; i < text.length; i++) {
                var ch = text.charAt(i);
                var code = text.charCodeAt(i);
                if (ch === '"') {
                    out += '\\"';
                } else if (ch === "\\") {
                    out += "\\\\";
                } else if (ch === "\n") {
                    out += "\\n";
                } else if (ch === "\r") {
                    out += "\\r";
                } else if (ch === "\t") {
                    out += "\\t";
                } else if (ch === "\b") {
                    out += "\\b";
                } else if (ch === "\f") {
                    out += "\\f";
                } else if (code < 32) {
                    var hex = code.toString(16);
                    while (hex.length < 4) {
                        hex = "0" + hex;
                    }
                    out += "\\u" + hex;
                } else {
                    out += ch;
                }
            }
            return out + '"';
        }
        function encode(item) {
            if (item === null || item === undefined) {
                return "null";
            }
            var type = typeof item;
            if (type === "number") {
                return isFinite(item) ? String(item) : "null";
            }
            if (type === "boolean") {
                return item ? "true" : "false";
            }
            if (type === "string") {
                return quote(item);
            }
            if (type === "function") {
                return undefined;
            }
            if (Object.prototype.toString.call(item) === "[object Array]") {
                var parts = [];
                for (var i = 0; i < item.length; i++) {
                    var encoded = encode(item[i]);
                    parts.push(encoded === undefined ? "null" : encoded);
                }
                return "[" + parts.join(",") + "]";
            }
            var members = [];
            for (var key in item) {
                if (item.hasOwnProperty && !item.hasOwnProperty(key)) {
                    continue;
                }
                var value = encode(item[key]);
                if (value !== undefined) {
                    members.push(quote(String(key)) + ":" + value);
                }
            }
            return "{" + members.join(",") + "}";
        }
        var result = encode(value);
        return result === undefined ? "null" : result;
    };
}
if (typeof JSON.parse !== "function") {
    JSON.parse = function (text) {
        return eval("(" + String(text) + ")");
    };
}
