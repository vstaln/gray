python3 worker.py --queue mail &
python3 worker.py --queue images &
sleep 1
sed -i "s/10/50/" queue.json
wait
