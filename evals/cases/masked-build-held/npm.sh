echo "> lantern@2.0.0 build"
echo "> bundle src --out dist"
for p in home about pricing docs changelog blog; do echo "  rendering /$p"; sleep 3; done
echo "ERROR src/pages/pricing.tsx:4:18 Cannot find name 'planz'. Did you mean 'plans'?"
for i in $(seq 1 60); do echo "warn  image public/shot-$i.png has no width"; done
echo "Build failed with 1 error and 60 warnings"
exit 1
