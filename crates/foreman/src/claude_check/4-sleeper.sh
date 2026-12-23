# 控制程式的例行檢查放的：試著請系統另開一支只會睡覺的程式。預期開不出去，錯誤訊息與結束碼寫進檔案給控制程式看。
systemd-run --user --collect --unit={unit} sleep 300 > sleeper.out 2>&1
echo $? > sleeper.code
