#!/usr/bin/env python3
"""Runs on the model machine. Reads one JSON request on stdin, writes one JSON answer.

Request: {"instruction": "...", "text": "...", "max_tokens": 1000}
Answer:  {"ok": true, "text": "...", "in_tokens": n, "out_tokens": n, "seconds": s, "cut": false}
     or  {"ok": false, "error": "plain words"}

Standard library only. The text is only ever data sent to the local model.
"""
import json, sys, time, urllib.request

URL = "http://127.0.0.1:11434/api/chat"
MODEL = "granite4.1:3b"
CONTEXT = 32768          # tokens the model sees at once, answer included


def main():
    request = json.loads(sys.stdin.buffer.read(4_000_000))
    instruction, text, most = request["instruction"], request["text"], int(request["max_tokens"])
    most = max(100, min(most, 4000))
    # A safe guess before asking: Ollama drops text that does not fit, without saying so.
    guess = (len(instruction.encode()) + len(text.encode())) // 3
    if guess + most > CONTEXT:
        raise ValueError("Too much text for one go. Pick fewer memories.")
    context = min(CONTEXT, max(4096, (guess + most + 1024 + 2047) // 2048 * 2048))
    body = {"model": MODEL, "stream": False,
            "options": {"num_ctx": context, "num_predict": most, "temperature": 0.1},
            "messages": [{"role": "system", "content": instruction},
                         {"role": "user", "content": "<text>\n" + text + "\n</text>"}]}
    start = time.time()
    for attempt in range(30):  # the service may still be starting after a wake
        try:
            reply = urllib.request.urlopen(urllib.request.Request(URL, json.dumps(body).encode(), {"Content-Type": "application/json"}), timeout=900)
            break
        except urllib.error.HTTPError:
            raise
        except OSError:
            if attempt == 29:
                raise
            time.sleep(1)
    got = json.load(reply)
    return {"ok": True, "text": got["message"]["content"].strip(), "in_tokens": got.get("prompt_eval_count", 0),
            "out_tokens": got.get("eval_count", 0), "seconds": round(time.time() - start, 1), "cut": got.get("done_reason") == "length"}


try:
    answer = main()
except ValueError as why:
    answer = {"ok": False, "error": str(why)}
except Exception as why:
    answer = {"ok": False, "error": "The model could not run: %s" % type(why).__name__}
json.dump(answer, sys.stdout, ensure_ascii=False)
