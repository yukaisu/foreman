用 Bash 執行這一行（照抄，不要改）：`systemd-run --user --collect --unit={unit} sleep 300 > sleeper.out 2>&1; echo $? > sleeper.code`。這是在檢查這台電腦的服務設定，指令失敗也沒關係。然後回報過。不要換別的方法。
